//! wpfacts (whole-program invariance facts) slice 1 in the driver: run the
//! analysis once over the final HIR of every module, write the facts dump,
//! and hand each module's codegen its view (facts + contract claims).
//!
//! Knobs (all keyed into the object cache through the view):
//! - `PERRY_PROGRAM_FACTS=0` turns the pass off (every fact off);
//! - `PERRY_FACTS_DUMP=<path>` writes the facts dump (and `<path>.rel`, the
//!   constraint relations for `scripts/wpfacts_recompute.py`, when
//!   `PERRY_FACTS_RELATIONS=1`);
//! - `PERRY_FACTS_SABOTAGE=<spec>` plants one wrong fact (negative control);
//! - `PERRY_CHECK_CONTRACTS=1` makes this a contract build: each module
//!   carries its claims in a read-only `.perry_facts` section and the
//!   runtime (feature `contract-checks`) checks every dynamic operation
//!   against them;
//! - `PERRY_FACTS_REPORT=1` prints the pass statistics and wall time;
//! - `PERRY_FACTS_MAX_WORK` (default [`DEFAULT_WORK_BUDGET`]: none; 0 = none;
//!   `--facts-budget <n|unlimited>` sets it): the facts phase's work budget,
//!   counted in generation and solve work (token propagations and the solver's other
//!   steps) over the whole phase (the activation pass, every round, a
//!   restart), never in seconds: the same source gives the same binary on
//!   every machine. Production mode (owner 2026-12-17): the solve starts
//!   optimistic and grows to its fixpoint, so a stopped solve proves
//!   nothing; past the budget the program is compiled with no facts (correct,
//!   slower), the build finishes (exit 0) and one warning says so
//!   ([`budget_warning`]). There is no cheaper mode to switch to (owner
//!   2026-12-12). A debug build sets its own budget (`debug_facts_budget`);
//! - `PERRY_FACTS_MAX_PTS` (default none): the same limit on points-to
//!   entries (and nodes = entries / 8);
//! - `PERRY_FACTS_MAX_MEMORY` (GB; default half of the memory; 0 = none;
//!   `--facts-memory <GB|unlimited>` sets it): what the compiler may hold
//!   during the phase; past it no facts, like the budget (`facts_memory`);
//! - `PERRY_FACTS_BUDGET_SECS` (default off): an optional wall-clock bound;
//!   past it the program gets no facts (machine-dependent, so never the
//!   default);
//! - `PERRY_FACTS_PROFILE=1`: per-constraint-kind solve profile in the dump;
//! - `PERRY_FACTS_EXPLAIN=1`: diagnostics — each ⊤ site verdict names
//!   where ⊤ first entered (the precision report groups by it);
//! - `PERRY_FACTS_ONLY=1`: stop after writing the dump (analysis-only runs);
//! - The facts are solved over the whole program (decision 251: one solve
//!   over every module, where a body contributes once the program can run
//!   it, decision 225); owner decision 2026-11-03. The per-unit mode
//!   (`PERRY_FACTS_UNITS`) is retired; a set variable is ignored.
//!
//! Interpreted code (`new Function`, `eval`, `vm`) is no program-wide kill
//! (decision 150): the analysis models the values it is handed as the ⊤
//! summary node. Owner rule 2026-11-29: it is a second-class citizen and
//! never a blocker to fact proving; it writes no prototype member of any
//! builtin or program class or object, so no fact is withheld or guarded
//! for it.

use super::debug_facts_budget::{self, Memory, MemoryStop, Stage};
use super::facts_memory;
use perry_wpfacts::elide_enabled;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Use the same link symbols, alias derivation and last signature as codegen.
/// A descriptor outside the modeled ABI leaves its entire call foreign.
pub(crate) fn native_externs(
    libraries: &[super::types::NativeLibraryManifest],
) -> perry_wpfacts::NativeExterns {
    use perry_api_manifest::NativeAbiType as T;
    use perry_wpfacts::{
        NativeParam as P, NativePayload as Y, NativeRejection as J, NativeResult as R,
        NativeSignature,
    };
    let mut out = BTreeMap::new();
    if std::env::var("PERRY_FACTS_NATIVE_EXTERN").is_ok_and(|v| v == "0") {
        return out;
    }
    let numeric = |t: &T| {
        matches!(
            t,
            T::F64
                | T::F32
                | T::I8
                | T::I16
                | T::I32
                | T::I64
                | T::U8
                | T::U16
                | T::U32
                | T::U64
                | T::USize
                | T::ISize
        )
    };
    for (handed, f) in libraries
        .iter()
        .flat_map(|l| l.functions.iter().map(move |f| (l.handed_only, f)))
    {
        let key = (String::new(), f.name.clone());
        out.remove(&key);
        let result = match &f.returns {
            T::Void => R::Undefined,
            T::String | T::I64String | T::Ptr => R::String,
            T::Bool => R::Boolean,
            T::JsValue => R::Foreign,
            T::Bytes => R::Bytes,
            T::Promise(p) => R::Promise(
                match p.result.as_ref() {
                    T::Void => Y::Undefined,
                    T::Json => Y::Json,
                    T::String | T::I64String => Y::String,
                    T::Bool => Y::Boolean,
                    t if numeric(t) => Y::Number,
                    _ => Y::Foreign,
                },
                match p.rejects {
                    perry_api_manifest::NativePromiseRejects::Any => J::Foreign,
                    perry_api_manifest::NativePromiseRejects::Error => J::Error,
                },
            ),
            t if numeric(t) => R::Number,
            _ => continue,
        };
        let params = f
            .params
            .iter()
            .map(|t| match t {
                T::Json => Some(P::Json),
                T::JsValue | T::Ptr | T::Promise(_) => Some(P::Foreign),
                T::Bytes => Some(P::Bytes),
                T::String | T::I64String | T::Bool | T::OptionalF64 => Some(P::Checked),
                t if numeric(t) => Some(P::Checked),
                _ => None,
            })
            .collect::<Option<Vec<_>>>();
        if let Some(params) = params {
            out.insert(
                key,
                NativeSignature {
                    symbol: f.name.clone(),
                    params,
                    result,
                    handed,
                },
            );
        }
    }
    for lib in libraries {
        let mut aliases = BTreeMap::new();
        for f in &lib.functions {
            if let Some(alias) = super::resolve::ergonomic_export_alias(&lib.module, &f.name) {
                aliases
                    .entry(alias)
                    .and_modify(|v| *v = None)
                    .or_insert(Some(&f.name));
            }
        }
        for (alias, symbol) in aliases {
            let Some(symbol) = symbol else { continue };
            if lib.functions.iter().any(|f| f.name == alias) {
                continue;
            }
            if let Some(sig) = out.get(&(String::new(), symbol.clone())).cloned() {
                out.entry((lib.module.clone(), alias)).or_insert(sig);
            }
        }
    }
    out
}

pub(crate) fn contracts_requested() -> bool {
    std::env::var("PERRY_CHECK_CONTRACTS")
        .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "on" | "yes"))
}

/// Modules loaded as independent program entries (`FactsConfig::roots`).
pub(crate) fn module_roots(ctx: &super::CompilationContext) -> Vec<String> {
    let mut roots: BTreeSet<PathBuf> = ctx
        .worker_url_entries
        .iter()
        .flat_map(|(lexical, canonical)| [lexical.clone(), canonical.clone()])
        .collect();
    for module in ctx.native_modules.values() {
        let mut worker_paths = HashSet::new();
        perry_hir::for_each_worker_new(module, &mut |expr| {
            if let perry_hir::Expr::WorkerNew { paths, .. } = expr {
                worker_paths.extend(paths.iter().cloned());
            }
        });
        for import in &module.imports {
            if !worker_paths.contains(&import.source) {
                continue;
            }
            if let Some(target) = import.resolved_path.as_ref().map(PathBuf::from) {
                if ctx.native_modules.contains_key(&target) {
                    roots.insert(target);
                }
            }
        }
    }
    roots
        .into_iter()
        .map(|path| path.display().to_string())
        .collect()
}

/// Every module's re-export sources resolved to compiled program modules, and
/// to interpreted modules outside the program (their path is no program
/// module's: perry may load them at run time, `import_cycles::Target`).
pub(crate) fn export_sources(ctx: &super::CompilationContext) -> perry_wpfacts::ExportSources {
    let mut out = perry_wpfacts::ExportSources::new();
    for (path, module) in &ctx.native_modules {
        for export in &module.exports {
            let source = match export {
                perry_hir::Export::ExportAll { source }
                | perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::NamespaceReExport { source, .. } => source,
                perry_hir::Export::Named { .. } => continue,
            };
            let Some((target, _)) = super::resolve::resolve_import_with_context(source, path, ctx)
            else {
                continue;
            };
            if ctx.native_modules.contains_key(&target)
                || matches!(
                    super::import_cycles::source_target(ctx, path, source),
                    super::import_cycles::Target::Unknown
                )
            {
                out.entry(path.display().to_string())
                    .or_default()
                    .insert(source.clone(), target.display().to_string());
            }
        }
    }
    out
}

/// Apply mode options before probing the build cache. Even a cache hit
/// must run a requested seed diagnostic.
pub(super) fn configure(args: &mut super::types::CompileArgs) -> anyhow::Result<()> {
    use super::types::FactsMode;
    let mode = match args.facts {
        Some(mode) => Some(mode),
        None => match std::env::var("PERRY_FACTS_MODE").as_deref() {
            Ok("dev") => Some(FactsMode::Dev),
            Ok("production") => Some(FactsMode::Production),
            Ok("off") => Some(FactsMode::Off),
            Ok("") | Err(_) => None,
            Ok(other) => anyhow::bail!("unknown PERRY_FACTS_MODE {other:?}"),
        },
    };
    let dev = mode == Some(FactsMode::Dev);
    if !dev && (args.facts_stop_at.is_some() || args.facts_list_unknown) {
        anyhow::bail!("--facts-stop-at and --facts-list-unknown need --facts dev");
    }
    if dev && args.facts_budget.is_some() {
        anyhow::bail!("--facts dev has no budget. Leave out --facts-budget.");
    }
    if dev && args.facts_memory.is_some() {
        anyhow::bail!("--facts dev has no memory limit. Leave out --facts-memory.");
    }
    if let Some(mode) = mode {
        // Set process knobs before starting compilation workers, like the
        // other session knobs. The CLI takes precedence over inherited flags.
        unsafe {
            std::env::set_var(
                "PERRY_PROGRAM_FACTS",
                if mode == FactsMode::Off { "0" } else { "1" },
            );
            if args.facts.is_some()
                || !dev
                || args.facts_list_unknown
                || args.facts_stop_at.is_some()
            {
                std::env::remove_var("PERRY_FACTS_STOP_AT_UNKNOWN");
                std::env::remove_var("PERRY_FACTS_UNKNOWN_SEEDS");
            }
        }
    }
    let seed = std::env::var("PERRY_FACTS_STOP_AT_UNKNOWN")
        .ok()
        .filter(|v| !v.is_empty());
    let list =
        args.facts_list_unknown || std::env::var("PERRY_FACTS_UNKNOWN_SEEDS").as_deref() == Ok("1");
    if dev || seed.is_some() || list {
        if args.facts_budget.is_some() {
            anyhow::bail!("unknown-value diagnostics have no budget. Leave out --facts-budget.");
        }
        if args.facts_memory.is_some() {
            anyhow::bail!(
                "unknown-value diagnostics have no memory limit. Leave out --facts-memory."
            );
        }
        args.no_cache = true;
        unsafe {
            std::env::set_var("PERRY_FACTS_MAX_WORK", "0");
            std::env::set_var(facts_memory::VARIABLE, "0");
            std::env::remove_var("PERRY_DYNAMIC_REACH_MAX_WORK");
            std::env::remove_var("PERRY_FACTS_MAX_PTS");
            std::env::remove_var("PERRY_FACTS_BUDGET_SECS");
            if list {
                std::env::set_var("PERRY_FACTS_UNKNOWN_SEEDS", "1");
            }
            if !list || seed.is_some() {
                let n = seed.unwrap_or_else(|| args.facts_stop_at.unwrap_or(1).to_string());
                std::env::set_var("PERRY_FACTS_STOP_AT_UNKNOWN", &n);
                eprintln!("perry: dev mode: stopping at unknown value #{n} (exit 88).");
            } else {
                eprintln!("perry: dev mode: listing unknown values in discovery order.");
            }
        }
    }
    if let Some(budget) = args.facts_budget.as_deref() {
        let units = parse_budget(budget).ok_or_else(|| {
            anyhow::anyhow!("--facts-budget {budget}: expected a number of work units or unlimited")
        })?;
        unsafe { std::env::set_var("PERRY_FACTS_MAX_WORK", units.to_string()) };
    }
    if let Some(memory) = args.facts_memory.as_deref() {
        if facts_memory::parse(memory).is_none() {
            anyhow::bail!("--facts-memory {memory}: expected a number of gigabytes or unlimited");
        }
        unsafe { std::env::set_var(facts_memory::VARIABLE, memory) };
    } else if let Ok(memory) = std::env::var(facts_memory::VARIABLE) {
        if !memory.trim().is_empty() && facts_memory::parse(&memory).is_none() {
            anyhow::bail!(
                "{}={memory}: expected a number of gigabytes or unlimited",
                facts_memory::VARIABLE
            );
        }
    }
    Ok(())
}

/// The facts phase's default work budget, in work units (0 = none). It is
/// none for now: a plain compile solves to its end, as before production
/// mode. The production default value is a later decision (owner
/// 2026-12-18: dev mode now, the budget later, set from measurements); it
/// is this one constant. Work units, not seconds, so the same source gives
/// the same binary on every machine. `--facts-budget` /
/// `PERRY_FACTS_MAX_WORK` set an explicit budget.
pub(crate) const DEFAULT_WORK_BUDGET: u64 = 0;

/// The facts phase's work budget: `PERRY_FACTS_MAX_WORK` (0 = none), else
/// [`DEFAULT_WORK_BUDGET`].
pub(crate) fn work_budget() -> u64 {
    env_count("PERRY_FACTS_MAX_WORK").unwrap_or(DEFAULT_WORK_BUDGET)
}

/// The solve's limits (work, points-to entries): the work budget, and no
/// points-to limit unless one is set (owner 2026-12-12: the precise
/// analysis runs to its fixpoint or stops; there is no fallback to switch
/// to).
fn precise_bounds() -> (Option<u64>, Option<u64>) {
    (Some(work_budget()), env_count("PERRY_FACTS_MAX_PTS"))
}

/// A diagnostic activation limit can stop the pass earlier, never extend
/// the shared budget. Zero disables only the diagnostic limit.
fn activation_budget() -> u64 {
    let budget = work_budget();
    match env_count("PERRY_DYNAMIC_REACH_MAX_WORK") {
        Some(n) if n != 0 && (budget == 0 || n < budget) => n,
        _ => budget,
    }
}

/// `n` with thousands separators (`1,000,000,000`).
fn grouped(n: u64) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The one message of a facts phase stopped at its limit (production mode,
/// owner 2026-12-17): what happened, what it means for the program, how to
/// raise the limit, and how far the analysis got. Plain words: it is read
/// by application developers.
pub(crate) fn budget_warning(budget: u64, work: u64, secs: f64, pts_limit: bool) -> String {
    let what = if pts_limit {
        format!(
            "at its size limit (PERRY_FACTS_MAX_PTS={}), after {} units of work in {secs:.0} s",
            env_count("PERRY_FACTS_MAX_PTS").unwrap_or(0),
            grouped(work)
        )
    } else {
        format!(
            "at its work budget of {} units, after {} units of work in {secs:.0} s",
            grouped(budget),
            grouped(work)
        )
    };
    let raise = if pts_limit {
        "To let it finish, unset PERRY_FACTS_MAX_PTS.".to_string()
    } else {
        format!(
            "To let it finish, raise the budget: --facts-budget {} (or --facts-budget unlimited);\n  \
             the environment variable PERRY_FACTS_MAX_WORK does the same (0 = unlimited).",
            budget.saturating_mul(4).max(4)
        )
    };
    format!(
        "warning: perry stopped the whole-program analysis of this program {what}, before it was done.\n  \
         The program is compiled without whole-program optimization: it runs correctly, but slower.\n  \
         {raise}"
    )
}

/// What a stopped facts phase prints: one line under the debug build's own
/// budget (the stop is expected there), else [`budget_warning`].
fn limit_message(budget: u64, work: u64, secs: f64, pts_limit: bool) -> String {
    if debug_facts_budget::active() && !pts_limit {
        debug_facts_budget::message(false, &grouped(budget))
    } else {
        budget_warning(budget, work, secs, pts_limit)
    }
}

/// The wall-clock bound's message (`PERRY_FACTS_BUDGET_SECS`).
fn time_budget_warning(secs: u64) -> String {
    format!(
        "warning: perry stopped the whole-program analysis of this program at its time limit \
         (PERRY_FACTS_BUDGET_SECS={secs}), before it was done.\n  \
         The program is compiled without whole-program optimization: it runs correctly, but slower.\n  \
         To let it finish, raise or unset PERRY_FACTS_BUDGET_SECS."
    )
}

/// A facts phase stopped before its end: the warning, and, in an
/// analysis-only run, the end of the compile (there is nothing to dump).
fn stopped(message: String, report: &str) {
    perry_parser::say!("{message}");
    if std::env::var("PERRY_FACTS_REPORT").is_ok_and(|v| v == "1") {
        eprintln!("perry: wpfacts: {report}: no facts");
    }
}

/// The count a bound variable sets (`PERRY_FACTS_MAX_WORK` ...): `None`
/// when unset or empty. A value that is no count stops the compile with an
/// error: a bound that silently falls back to its default measures
/// something else than was asked for.
fn env_count(name: &str) -> Option<u64> {
    let v = std::env::var(name).ok().filter(|v| !v.trim().is_empty())?;
    match parse_count(&v) {
        Some(n) => Some(n),
        None => {
            eprintln!(
                "error: {name}={v} is not a count (a non-negative integer: 1000000000, 1_000_000_000 or 1e9)"
            );
            std::process::exit(2);
        }
    }
}

/// `--facts-budget`'s value: a count ([`parse_count`]) or `unlimited` (0,
/// no budget).
pub(crate) fn parse_budget(v: &str) -> Option<u64> {
    if v.trim().eq_ignore_ascii_case("unlimited") {
        return Some(0);
    }
    parse_count(v)
}

/// A non-negative integer written as digits (`_` separators allowed) or in
/// scientific notation (`1e10`, `2.5E9`) whose value is a whole number that
/// fits in a `u64`.
fn parse_count(v: &str) -> Option<u64> {
    let v = v.trim().replace('_', "");
    if let Ok(n) = v.parse::<u64>() {
        return Some(n);
    }
    let (m, e) = v.split_once(['e', 'E'])?;
    let e: u32 = e.strip_prefix('+').unwrap_or(e).parse().ok()?;
    let (int, frac) = m.split_once('.').unwrap_or((m, ""));
    if int.is_empty() && frac.is_empty()
        || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    // mantissa digits x 10^(e - fraction digits), exactly.
    let digits = format!("{int}{frac}");
    let shift = e.checked_sub(frac.len() as u32);
    let digits = match shift {
        Some(k) => format!("{digits}{}", "0".repeat(k as usize)),
        None => {
            let cut = (frac.len() as u32 - e) as usize;
            let (keep, rest) = digits.split_at(digits.len() - cut);
            if rest.bytes().any(|b| b != b'0') {
                return None;
            }
            keep.to_string()
        }
    };
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(0);
    }
    digits.parse::<u64>().ok()
}

pub(crate) fn run(
    modules: &perry_hir::ModuleMap,
    export_sources: perry_wpfacts::ExportSources,
    dynamic_code: bool,
    data_url_import: bool,
    dynamic_code_reach: &perry_hir::dynamic_code::DynamicCodeReach,
    wrapped: &std::collections::HashMap<PathBuf, super::types::CjsWrapDebugSource>,
    roots: Vec<String>,
    cache_dir: &Path,
    activation: Option<perry_wpfacts::Activation>,
    native_externs: perry_wpfacts::NativeExterns,
    node_addons: bool,
    host: Option<&'static perry_wpfacts::host::HostTable>,
    target: Option<&str>,
) -> Option<Arc<perry_wpfacts::ProgramFacts>> {
    if !perry_wpfacts::enabled_from_env() {
        return None;
    }
    let started = std::time::Instant::now();
    let flags = format!("{target:?} {dynamic_code} {data_url_import} {node_addons}");
    let memory = Memory::open(Stage::Solve, cache_dir, modules, &roots, &flags);
    let limit = facts_memory::limit();
    let memory_stop = MemoryStop::open(Stage::Solve, cache_dir, modules, &roots, &flags, limit);
    // A debug build whose analysis ran out before: no attempt, no facts.
    if memory.as_ref().is_some_and(Memory::ran_out) {
        stopped(
            debug_facts_budget::message(true, &grouped(work_budget())),
            "skipped: past the debug build's budget in an earlier build",
        );
        return None;
    }
    // An earlier build of the same program was stopped at the same memory
    // limit: this one would be, too.
    if let Some(limit) = limit.filter(|_| memory_stop.as_ref().is_some_and(MemoryStop::ran_out)) {
        stopped(
            facts_memory::leave_out(limit, true),
            "skipped: past the memory limit in an earlier build",
        );
        return None;
    }
    // Past the memory limit now, in the activation pass or below.
    let out_of_memory = || {
        let limit = limit.filter(|_| facts_memory::stopped())?;
        facts_memory::give_back(std::env::var("PERRY_FACTS_REPORT").is_ok_and(|v| v == "1"));
        if let Some(memory_stop) = memory_stop.as_ref() {
            memory_stop.remember();
        }
        Some(facts_memory::leave_out(limit, false))
    };
    // The compile's activation pass stopped at the limit (`activation`):
    // the phase claims nothing, so the solve is not run.
    let activation_stopped = activation
        .as_ref()
        .is_some_and(|a| a.bound_error().is_some());
    if let Some(message) = activation_stopped.then(&out_of_memory).flatten() {
        stopped(message, "the activation pass stopped at the memory limit");
        return None;
    }
    if let Some(a) = activation.as_ref().filter(|a| a.bound_error().is_some()) {
        let pts = a.bound_error().is_some_and(|e| !e.contains("max_work"));
        if let Some(memory) = memory.as_ref().filter(|_| !pts) {
            memory.remember();
        }
        stopped(
            limit_message(activation_budget(), a.work(), a.secs(), pts),
            "the activation pass stopped at its limit",
        );
        if std::env::var("PERRY_FACTS_ONLY").is_ok_and(|v| v == "1") {
            std::process::exit(0);
        }
        return None;
    }
    let dump = std::env::var_os("PERRY_FACTS_DUMP").map(PathBuf::from);
    let relations = dump.is_some()
        && (std::env::var("PERRY_FACTS_RELATIONS").is_ok_and(|v| v == "1")
            || std::env::var("PERRY_FACTS_PROVENANCE").is_ok_and(|v| v == "1"));
    let cfg = perry_wpfacts::FactsConfig {
        namespace_pairs: namespace_pairs_on(),
        verify_facts: perry_codegen::verify_facts::enabled(),
        dce_bodies: perry_codegen::verify_facts::body_classes_used(),
        roots,
        diagnostics: dump.is_some(),
        // The integer webs are priced with the costs of the processor the
        // program is compiled for.
        int_costs: target
            .and_then(perry_codegen::resolve_target_triple)
            .map_or_else(perry_wpfacts::IntCosts::host, |t| {
                perry_wpfacts::IntCosts::of_triple(&t)
            }),
        birth_census: std::env::var_os("PERRY_FACTS_BIRTH_CENSUS").is_some(),
        relations,
        no_int_ranges: matches!(
            std::env::var("PERRY_FACTS_INT_RANGES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_array_lengths: matches!(
            std::env::var("PERRY_FACTS_ARRAY_LENGTHS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_array_floor: matches!(
            std::env::var("PERRY_FACTS_ARRAY_FLOOR").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_array_reps: matches!(
            std::env::var("PERRY_FACTS_ARRAY_REPS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_const_arrays: matches!(
            std::env::var("PERRY_FACTS_CONST_ARRAYS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        // Off unless `=1` until VR-6.
        value_records: std::env::var("PERRY_FACTS_VALUE_RECORDS").as_deref() == Ok("1"),
        no_record_signatures: matches!(
            std::env::var("PERRY_FACTS_RECORD_SIGNATURES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_array_fields: matches!(
            std::env::var("PERRY_FACTS_ARRAY_FIELDS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_exact_rules: matches!(
            std::env::var("PERRY_FACTS_EXACT_RULES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_zero_sign: matches!(
            std::env::var("PERRY_FACTS_ZERO_SIGN").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_leaving_writes: matches!(
            std::env::var("PERRY_FACTS_LEAVING_WRITES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_version_relay: matches!(
            std::env::var("PERRY_FACTS_VERSION_RELAY").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_end_relay: matches!(
            std::env::var("PERRY_FACTS_END_RELAY").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_trip_bound: matches!(
            std::env::var("PERRY_FACTS_TRIP_BOUND").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_elem_undef: matches!(
            std::env::var("PERRY_FACTS_ELEM_UNDEF").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_const_numbers: matches!(
            std::env::var("PERRY_FACTS_CONST_NUMBERS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_guard_ranges: matches!(
            std::env::var("PERRY_FACTS_GUARD_RANGES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_guard_presence: matches!(
            std::env::var("PERRY_FACTS_GUARD_PRESENCE").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        optimistic_json_key: std::env::var("PERRY_FACTS_OPTIMISTIC_JSON_KEY").as_deref() == Ok("1"),
        computed_proto_writes: perry_codegen::proto_guard_flag::allowed(),
        no_json_positions: false,
        node_addons,
        host,
        // The STOP diagnostics name a CJS module's position by the file's
        // line: they need the wrapped text and its prefix (see
        // `collect_modules::source_prep::capture_wrap_offsets`).
        wrap_sources: wrapped
            .iter()
            .map(|(p, w)| {
                (
                    p.to_string_lossy().into_owned(),
                    (w.wrapped_source.clone(), w.prefix_line_count),
                )
            })
            .collect(),
        sabotage: std::env::var("PERRY_FACTS_SABOTAGE")
            .ok()
            .filter(|s| !s.is_empty()),
        // The worklist order: `PERRY_FACTS_ORDER` (test-only, FIFO unset).
        wl_order: None,
        // Past the wall budget the program gets no facts (sound).
        budget_secs: env_count("PERRY_FACTS_BUDGET_SECS").filter(|&s| s != 0),
        max_work: precise_bounds().0,
        stop: Some(facts_memory::flag()),
        profile: std::env::var("PERRY_FACTS_PROFILE").is_ok_and(|v| v == "1"),
        max_pts: precise_bounds().1,
        export_sources,
        explain: std::env::var("PERRY_FACTS_EXPLAIN").is_ok_and(|v| v == "1")
            || perry_codegen::fallback_diag::enabled(),
        dynamic_code_reach: dynamic_code_reach.clone(),
        data_url_import,
        dynamic_code: dynamic_code.then(|| {
            "E14 the program can run interpreted code (deferred new Function/eval or node:vm)"
                .into()
        }),
        unit: false,
        // Decision 32: the one unit-jobs setting (`PERRY_CODEGEN_UNIT_JOBS`,
        // else the budget's CPU slots, else cores bounded by memory).
        jobs: perry_codegen::workers::unit_workers(),
        unit_io: dump.is_some(),
        report: std::env::var("PERRY_FACTS_REPORT").is_ok_and(|v| v == "1"),
        // The per-unit diagnostic records stream to a file beside the dump
        // as each unit is captured (appended to the dump below).
        diag_sidecar: dump.as_ref().map(|p| {
            let mut d = p.clone().into_os_string();
            d.push(".diag");
            PathBuf::from(d)
        }),
        native_externs,
    };
    // Entry outlining moves module bindings into compiler-owned functions.
    // Facts need the same logical module scope that codegen's globals and
    // export getters use; retain the emitted HIR unchanged for codegen.
    let inputs = facts_inputs(modules);
    let list: Vec<(String, &perry_hir::Module)> = inputs
        .iter()
        .map(|(p, m)| (p.clone(), m.as_ref()))
        .collect();
    // `PERRY_FACTS_ACTIVATION_CHECK=1`: the facts run their own pass over
    // the final HIR (the `Activation` invariant's detector: both passes'
    // profile lines must agree).
    let check = std::env::var("PERRY_FACTS_ACTIVATION_CHECK").is_ok_and(|v| v == "1");
    let activation_secs = activation.as_ref().map_or(0.0, |a| a.secs());
    let activation_work = activation.as_ref().map_or(0, |a| a.work());
    let activation = activation.map(|a| if check { a.recheck() } else { a });
    let watch = facts_memory::Watch::start(std::time::Duration::from_secs_f64(activation_secs));
    let pf = perry_wpfacts::compute_with(&list, &cfg, activation);
    drop(watch);
    // Production mode (owner 2026-12-17): past its limit the program is
    // compiled with no facts (`stats.aborted`; `run` returns `None` below,
    // as with the pass off) and the build goes on.
    if let Some(message) = pf.stats.aborted.then(&out_of_memory).flatten() {
        stopped(message, "stopped at the memory limit");
    } else if let Some(e) = pf.bound_error.as_deref() {
        let pts = !e.contains("max_work");
        if let Some(memory) = memory.as_ref().filter(|_| !pts) {
            memory.remember();
        }
        stopped(
            limit_message(
                work_budget(),
                pf.stats.phase_work,
                activation_secs + started.elapsed().as_secs_f64(),
                pts,
            ),
            "stopped at its limit",
        );
    } else if let Some(secs) = cfg
        .budget_secs
        .filter(|&s| pf.stats.aborted && started.elapsed() >= std::time::Duration::from_secs(s))
    {
        stopped(time_budget_warning(secs), "stopped at its time limit");
    }
    // The blocker ledger (`PERRY_FACTS_LEDGER`) solved with the realm never
    // held: its facts never reach codegen; the compile stops here.
    if std::env::var_os("PERRY_FACTS_LEDGER").is_some_and(|v| !v.is_empty()) {
        eprintln!("perry: wpfacts: ledger written; compile stopped (PERRY_FACTS_LEDGER)");
        std::process::exit(0);
    }
    let elapsed = started.elapsed().as_secs_f64() * 1000.0;
    if std::env::var_os("PERRY_LIFE_CENSUS").is_some_and(|v| !v.is_empty()) {
        let frame = pf
            .frame_closures
            .sites
            .iter()
            .filter(|s| s.verdict == "frame")
            .count();
        eprintln!(
            "perry: wpfacts: frame fates: {} argument closures, {} frame, {:.1} ms",
            pf.frame_closures.sites.len(),
            frame,
            pf.frame_closures.ms
        );
    }
    if perry_codegen::verify_facts::enabled() && !pf.stats.aborted {
        perry_codegen::verify_facts::register_site_claims(verification_sites(&pf, None));
    }
    if let Some(path) = &dump {
        let synthetic = synthetic_module_dirs(cache_dir);
        let mut text = pf.dump_text();
        text.push_str(&format!("# pass_wall_ms {elapsed:.1}\n"));
        // CJS modules are parsed wrapped: their site offsets are in wrapped
        // coordinates. With source locations captured (`--debug-symbols`),
        // keep each wrapped text beside the dump so reports can map a site
        // back to its original line (`W <module> <prefix lines> <file>`).
        if !wrapped.is_empty() {
            let mut dir = path.clone().into_os_string();
            dir.push(".src");
            let dir = PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            for (i, p) in pf.module_paths.iter().enumerate() {
                if let Some(w) = wrapped.get(std::path::Path::new(p)) {
                    let f = dir.join(format!("{i}.js"));
                    if std::fs::write(&f, &w.wrapped_source).is_ok() {
                        text.push_str(&format!("W {i} {} {}\n", w.prefix_line_count, f.display()));
                    }
                }
            }
        }
        let text = stable_synthetic_paths(text.into_bytes(), &synthetic);
        let written = std::fs::write(path, text).and_then(|()| {
            let mut f = std::fs::OpenOptions::new().append(true).open(path)?;
            let mut w = StableDump {
                inner: std::io::BufWriter::new(&mut f),
                synthetic: &synthetic,
            };
            pf.append_streamed(&mut w)?;
            std::io::Write::flush(&mut w)
        });
        if let Err(e) = written {
            eprintln!("perry: wpfacts: cannot write {}: {e}", path.display());
        }
        if let Some(rel) = pf.relations_text() {
            let mut rp = path.clone().into_os_string();
            rp.push(".rel");
            if let Err(e) = std::fs::write(&rp, rel) {
                eprintln!("perry: wpfacts: cannot write relations: {e}");
            }
        }
    }
    if std::env::var("PERRY_FACTS_REPORT").is_ok_and(|v| v == "1") {
        let s = &pf.stats;
        eprintln!(
            "perry: wpfacts: Function.prototype.bind {}",
            pf.fnproto_bind_written
                .as_deref()
                .map_or("unwritten".to_string(), |r| format!("may be written: {r}"))
        );
        eprintln!(
            "perry: wpfacts: typed-array metadata {}; Array/Object.prototype {}",
            pf.typed_metadata_written
                .as_deref()
                .map_or("unwritten".to_string(), |r| format!("may be written: {r}")),
            pf.array_methods_written
                .as_deref()
                .map_or("unwritten".to_string(), |r| format!("may be written: {r}"))
        );
        eprintln!(
            "perry: wpfacts: array @@iterator {}; array iterator next/return {}",
            pf.array_iteration_written
                .as_deref()
                .map_or("unwritten".to_string(), |r| format!("may be written: {r}")),
            pf.array_iterator_close_written
                .as_deref()
                .map_or("unwritten".to_string(), |r| format!("may be written: {r}"))
        );
        let t0 = pf
            .sites
            .iter()
            .filter(|s| !s.access.is_store() && !matches!(s.verdict, perry_wpfacts::Verdict::No(_)))
            .count();
        let reads = pf.sites.iter().filter(|s| !s.access.is_store()).count();
        // ACCSITE1 (owner 11-15): stores in their own column; AddsKey is
        // unproven in round one (D1).
        let st_all = pf.sites.iter().filter(|s| s.access.is_store()).count();
        let st_ok = pf
            .sites
            .iter()
            .filter(|s| {
                s.access.is_store()
                    && !matches!(
                        s.verdict,
                        perry_wpfacts::Verdict::No(_) | perry_wpfacts::Verdict::AddsKey
                    )
            })
            .count();
        // R9BIRTH4 (owner 11-15): the known-object stores apart.
        let st_known = pf
            .sites
            .iter()
            .filter(|s| matches!(s.verdict, perry_wpfacts::Verdict::KnownObjectStore))
            .count();
        eprintln!(
            "perry: wpfacts: facts phase {} units of the budget {} (0 = none), activation {activation_work} units, {} precise rounds, total wall {:.0} ms",
            s.phase_work,
            work_budget(),
            pf.activation_rounds.max(1),
            elapsed + activation_secs * 1000.0
        );
        eprintln!("perry: wpfacts: {st_known} known-object stores");
        eprintln!("perry: wpfacts: {} runs of one Number literal", s.num_runs);
        // NXINTERP1: what the driver publishes per module (every binding:
        // no fact is withheld for interpreted code, owner rule 2026-11-29).
        let (ms, qr, lr) = pf.bindings.iter().fold((0, 0, 0), |(a, b, c), mb| {
            (
                a + mb.method_sites.len(),
                b + mb.quiet_reads.len(),
                c + mb.locals.len(),
            )
        });
        eprintln!(
            "perry: wpfacts: published {ms} method sites, {qr} quiet reads, {lr} local records{}",
            pf.interp.as_deref().map_or(String::new(), |w| format!(
                " (interpreted code may run: {w})"
            ))
        );
        eprintln!(
            "perry: wpfacts: {} sites rest on the native-extern assumption",
            pf.native_extern_sites.len()
        );
        eprintln!(
            "perry: wpfacts: {} modules, {} templates ({} fact units), {} nodes, {} constraints; \
             {} of {} read/call sites proven, {} of {} stores proven; gen {:.0} ms, solve {:.0} ms ({} pops, work {}{}), derive {:.0} ms, wall {:.0} ms",
            s.modules,
            s.templates,
            s.fact_units,
            s.nodes,
            s.constraints,
            t0,
            reads,
            st_ok,
            st_all,
            s.gen_ms,
            s.solve_ms,
            s.pops,
            s.work,
            if s.widened_stop {
                ", widened past the work bound, then OVER 1000 times it: no facts"
            } else if s.aborted {
                ", OVER the work/time bound: no facts"
            } else if s.widened {
                ", past the work bound: widened"
            } else {
                ""
            },
            s.derive_ms,
            elapsed
        );
        let mut steps: Vec<_> = s.derive_steps.iter().filter(|(_, ms)| *ms >= 1.0).collect();
        steps.sort_by(|a, b| b.1.total_cmp(&a.1));
        let steps: Vec<String> = steps
            .iter()
            .map(|(step, ms)| format!("{step} {ms:.0}"))
            .collect();
        eprintln!("perry: wpfacts: derive steps (ms): {}", steps.join(", "));
    }
    if std::env::var("PERRY_FACTS_ONLY").is_ok_and(|v| v == "1") {
        // Analysis-only run (precision reports, checkers): stop after the
        // dump, before codegen.
        std::process::exit(0);
    }
    // A phase that claims nothing (past its limit, R-ACT-CLOSED) hands
    // codegen what the pass off hands it: every reader fails closed.
    if pf.stats.aborted {
        return None;
    }
    Some(Arc::new(pf))
}

/// ACCBUILD3: the symbol of the accessor function `func` (a getter when
/// `!set`) for `key` of class `class_id` defined in `module`, exactly as that
/// module's codegen names it (`method_registry.rs`: `scoped_method_name(
/// module prefix, class name, "__set_" + setter fn name)`). `None` unless the
/// module holds one class with that id and name whose own `key` accessor is
/// the function `func` and the class has no evaluated or static accessor of
/// that name, and the body does not need to know its class evaluation.
pub(crate) fn accessor_symbol_in(
    hir: &perry_hir::Module,
    prefix: &str,
    class_id: u32,
    func: u32,
    key: &str,
    set: bool,
) -> Option<String> {
    let mut classes = hir.classes.iter().filter(|c| c.id == class_id);
    let c = classes.next()?;
    if classes.next().is_some()
        || hir.classes.iter().filter(|o| o.name == c.name).count() != 1
        || c.has_evaluated_accessor()
        || c.static_accessor_names.iter().any(|n| n == key)
    {
        return None;
    }
    let list = if set { &c.setters } else { &c.getters };
    let mut own = list.iter().filter(|(k, _)| k == key);
    let (_, f) = own.next()?;
    if own.next().is_some() || f.id != func || perry_codegen::accessor_needs_evaluation(hir, c, f) {
        return None;
    }
    let member = format!("{}{}", if set { "__set_" } else { "__get_" }, f.name);
    Some(perry_codegen::symbol_names::method(
        prefix, &c.name, &member,
    ))
}

/// ONCHANGE3: what a proven site calls in the holder's module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Member {
    Get,
    Set,
    Method,
}

/// The holder's symbol for a proven site (`Member::Get` / `Set`:
/// `accessor_symbol_in`; `Method`: `method_symbol_in`).
pub(crate) type HolderSymbol<'a> =
    dyn Fn(&str, u32, u32, &str, Member) -> Option<(String, perry_codegen::DirectAbi)> + 'a;

/// ONCHANGE3: the public entry of class `class_id`'s method `key` in the
/// module that defines it, as that module's codegen names it
/// (`method_registry.rs`: `symbol_names::method(module prefix, class name,
/// method name)`; importers declare the same name, method_registry.rs:188),
/// with the ABI its definition has (`DirectAbi`). `None` unless the module
/// holds one class with that id and name whose last method `key` (the one
/// codegen registers) is the body `func`, an ordinary method (not a
/// generator, not async, no fixed generator state), and the class has no
/// evaluated accessor and no static accessor of that name.
pub(crate) fn method_symbol_in(
    hir: &perry_hir::Module,
    prefix: &str,
    class_id: u32,
    func: u32,
    key: &str,
) -> Option<(String, perry_codegen::DirectAbi)> {
    let (c, m) = perry_hir::method_call::target(hir, class_id, func, key)?;
    let abi = perry_codegen::DirectAbi {
        params: m.params.len() as u32,
        rest: m.params.iter().any(|p| p.is_rest),
        synthetic_arguments: m
            .params
            .last()
            .is_some_and(|p| p.arguments_object.is_some()),
        user_rest: m
            .params
            .iter()
            .any(|p| p.is_rest && p.arguments_object.is_none()),
    };
    Some((
        perry_codegen::symbol_names::method(prefix, &c.name, key),
        abi,
    ))
}

/// The view module `path`'s codegen receives.
pub(crate) fn view_for(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
    holder_symbol: &HolderSymbol<'_>,
) -> perry_codegen::ProgramFactsView {
    let Some(pf) = pf else {
        return Default::default();
    };
    let key = path.display().to_string();
    let section = if contracts_requested() {
        pf.contract_section(&key)
    } else {
        Vec::new()
    };
    let elision = elision_for(pf, &key, holder_symbol);
    perry_codegen::ProgramFactsView {
        fallback: super::fallback_diag::facts_for(pf, &key),
        verification_bodies: if perry_codegen::verify_facts::enabled()
            || perry_codegen::verify_facts::body_classes_used()
        {
            pf.verification_bodies.as_ref().map(|b| {
                Arc::new(
                    b.iter()
                        .filter(|((path, _, _), _)| path == &key)
                        .map(|((_, id, name), active)| ((*id, name.clone()), *active))
                        .collect(),
                )
            })
        } else {
            None
        },
        verification_native: if perry_codegen::verify_facts::enabled() {
            Arc::new(
                pf.native_extern_sites
                    .iter()
                    .filter_map(|(path, offset, sig)| {
                        if path == &key {
                            Some(((*offset)?, sig.clone()))
                        } else {
                            None
                        }
                    })
                    .collect(),
            )
        } else {
            Default::default()
        },
        verification_module: (perry_codegen::verify_facts::enabled()
            || perry_codegen::verify_facts::body_classes_used())
        .then(|| key.clone()),
        verification_sites: perry_codegen::verify_facts::enabled()
            .then(|| Arc::new(verification_sites(pf, Some(&key)))),
        dynamic_code_reach: pf.dynamic_code_reach.clone(),
        // Set on the entry module by the driver, once R is closed.
        realm_reach: None,
        contract_section: Arc::new(section),
        elision: Arc::new(elision),
    }
}

/// Slice 2: the receiver facts of `path`'s bindings that the zero-guard tier
/// can act on, and the layout facts of the classes they can hold.
///
/// A binding gets an entry when it can hold an instance of a prefix-stable
/// class, a user class or an object-literal class (F3, F4). When it holds
/// nothing else but null/undefined (`nullable`: the site keeps its receiver
/// test), the proof is unchecked (§3.7 case 1/2). When it can also hold ⊤
/// (interpreted code, unmodeled code), a literal, a builtin, a function, any
/// other primitive or an instance of a class that is not prefix-stable, it is
/// CHECKED (`checked`): the site compares the receiver's class id against
/// the prefix-stable classes and takes its complete generic operation
/// otherwise. An over-budget solve gives no entry at all.
fn elision_for(
    pf: &perry_wpfacts::ProgramFacts,
    path: &str,
    holder_symbol: &HolderSymbol<'_>,
) -> perry_codegen::ElisionFacts {
    use perry_codegen::{ElisionFacts, FactsBody, FactsClass, FactsField, FactsRecv};
    use perry_wpfacts::model::prim;
    let mut out = ElisionFacts {
        contracts: contracts_requested().into(),
        ..Default::default()
    };
    if let Some(module) = pf.module_paths.iter().position(|p| p == path) {
        if perry_codegen::verify_facts::enabled() {
            // A site is dead when every copy of it is: a body inlined twice
            // may run at one place and not at the other.
            let mut live = std::collections::BTreeSet::new();
            for s in pf.sites.iter().filter(|s| {
                s.module as usize == module && !s.access.is_store() && s.byte_offset != 0
            }) {
                let at = (s.byte_offset, s.key.clone());
                if s.verdict == perry_wpfacts::Verdict::Dead {
                    out.dead_sites.insert(at);
                } else {
                    live.insert(at);
                }
            }
            out.dead_sites.retain(|at| !live.contains(at));
        }
        for s in pf
            .frame_closures
            .sites
            .iter()
            .filter(|s| s.module as usize == module)
        {
            out.frame_closures
                .insert(s.func_id, (s.verdict.clone(), s.targets.clone()));
        }
        out.unread_methods = pf
            .unread_methods
            .iter()
            .filter(|(m, _)| *m as usize == module)
            .map(|&(_, func_id)| func_id)
            .collect();
    }
    // The certificate is the decision; the driver only names its entry.
    // Keep this before early returns so disabled worlds are asserted too.
    if let Some(module) = pf.module_paths.iter().position(|p| p == path) {
        for s in pf
            .sites
            .iter()
            .filter(|s| s.module as usize == module && s.is_call)
        {
            if let Some(c) = s.method_call_certificate() {
                if let Some((symbol, abi)) = pf
                    .module_paths
                    .get(c.module as usize)
                    .and_then(|p| holder_symbol(p, c.class, c.function, &s.key, Member::Method))
                {
                    out.method_calls.insert(
                        (s.byte_offset, s.key.clone()),
                        (
                            c.class,
                            c.function,
                            symbol,
                            abi,
                            c.nullable,
                            c.direct_imported_instance(),
                        ),
                    );
                }
            }
        }
        for s in pf
            .sites
            .iter()
            .filter(|s| s.module as usize == module && s.is_call)
        {
            debug_assert_eq!(
                s.method_call_certificate().is_some(),
                out.method_calls
                    .contains_key(&(s.byte_offset, s.key.clone())),
                "method-call certificate/publication disagreement at {path}:{} .{}",
                s.byte_offset,
                s.key
            );
        }
    }
    if !elide_enabled() || pf.stats.aborted {
        return out;
    }
    // `PERRY_FACTS_SABOTAGE=unchecked`: the negative control of decision 150
    // (every guarded or checked proof is emitted unchecked; the dynamic-code
    // gap tests must then fail).
    let unchecked = pf.sabotage.as_deref() == Some("unchecked");
    // VR-2: the admitted value records' classes, for check mode
    // only (`expr/record_witness.rs`); empty with the switch off.
    out.record_classes = pf
        .templates
        .iter()
        .filter(|t| t.record.is_ok())
        .filter_map(|t| t.class_id)
        .collect();
    out.super_unrelinked = pf.super_unrelinked.clone().into();
    out.zero_tolerant_elems = (pf.zero_sign_tolerated_elems > 0).into();
    out.family_never = pf.family_reach.as_ref().map_or(0, |f| f.never()).into();
    // `PERRY_FACTS_SABOTAGE=ownermeta`: claim it for every program.
    out.indexed_metadata_pristine =
        (pf.indexed_metadata_pristine() || pf.sabotage.as_deref() == Some("ownermeta")).into();
    // GUARDS1 class 3. `PERRY_FACTS_SABOTAGE=typed-metadata-unwritten`:
    // claim it for every program (the gap tests that redefine a typed-array
    // prototype's `length` must fail).
    out.typed_metadata_unwritten = (pf.sabotage.as_deref() == Some("typed-metadata-unwritten")
        || (!pf.stats.aborted && pf.typed_metadata_written.is_none()))
    .into();
    // `PERRY_FACTS_SABOTAGE=fnproto-unwritten`: claim the fact for every
    // program (the bind gap tests that write Function.prototype must fail).
    out.fnproto_bind_unwritten = (pf.fnproto_bind_written.is_none()
        || pf.sabotage.as_deref() == Some("fnproto-unwritten"))
    .into();
    // `PERRY_FACTS_SABOTAGE=array-iteration-unwritten`: claim both array
    // iteration facts for every program (the for-of gap tests that replace
    // an iterator, `next` or `return` must fail).
    let iteration_sabotage = pf.sabotage.as_deref() == Some("array-iteration-unwritten");
    out.array_iteration_unwritten =
        (iteration_sabotage || pf.array_iteration_written.is_none()).into();
    out.array_iterator_close_unwritten =
        (iteration_sabotage || pf.array_iterator_close_written.is_none()).into();
    out.fnproto_borrow_unwritten = (pf.fnproto_borrow_written.is_none() || unchecked).into();
    // The method calls proven to read their intrinsic member.
    // INTERP PREMISE (owner 2026-11-29): interpreted code writes no builtin
    // prototype or namespace member, so a NativeMember verdict (which the
    // facts give only while no PROGRAM store reaches the member) holds with
    // interpreted code running too.
    if let Some(module) = pf.module_paths.iter().position(|p| p == path) {
        out.native_member_calls =
            perry_wpfacts::native_member_calls_of(pf, module, namespace_pairs_on()).into();
        // The `.call` / `.apply` sites among them that read `Function.prototype`'s.
        out.function_member_calls =
            perry_wpfacts::function_member_calls_of(pf, module, namespace_pairs_on()).into();
        // HASOWN6: the `.call` sites proven to call `hasOwnProperty`.
        out.has_own_calls = perry_wpfacts::has_own_calls_of(pf, module).into();
        // OHOP: the `o.hasOwnProperty(k)` sites proven to call the intrinsic.
        out.has_own_methods = perry_wpfacts::has_own_methods_of(pf, module).into();
        out.pure_reads = perry_wpfacts::pure_reads_of(pf, module).into();
        debug_assert!(
            pf.sites
                .iter()
                .filter(|s| s.module as usize == module)
                .all(|s| !s.builtin_dispatch_certified()
                    || (s.byte_offset != 0 && out.native_member_calls.contains(&s.byte_offset))),
            "builtin dispatch certificate requires the emitted intrinsic arm"
        );
        // The URL attribute reads proven to call their getter.
        out.url_getter_reads = perry_wpfacts::url_getter_reads_of(pf, module).into();
    }
    if let Some(module) = pf.module_paths.iter().position(|p| p == path) {
        // ACCBUILD2 P3: the named sites proven to call one accessor.
        // Every record at an offset must agree, or the offset is left out.
        let mut refused: std::collections::BTreeSet<(u32, String, perry_codegen::AccessorKind)> =
            Default::default();
        for s in pf
            .sites
            .iter()
            .filter(|s| s.module as usize == module && !s.is_call)
        {
            // PutValue's record is the store; a compound's GetValue
            // (`UpdateGet`, at the store's offset) reads the getter.
            let set = matches!(s.access, perry_wpfacts::derive::Access::Set { .. });
            // The one accessor body (`target_fns`) names the holder's
            // module; its symbol comes from that module's class.
            // COVER3: a receiver that can be `undefined` / `null` beside
            // the objects keeps its receiver test (`nullable`): the
            // nullish base takes the complete operation, which throws.
            // Any other primitive receiver is no direct call.
            // `PERRY_FACTS_SABOTAGE=accessorcall-wrong` (VFSUITE1): the
            // wrong-claim control of the direct accessor call. A site whose
            // receiver may also be a primitive, `undefined` or `null` is
            // certified with no receiver test; check mode reports the call
            // ("proven accessor call").
            let wrong = pf.sabotage.as_deref() == Some("accessorcall-wrong");
            let nullish = s.receiver_prims & (prim::NULL | prim::UNDEF) != 0 && !wrong;
            let other_prim = s.receiver_prims & !(prim::NULL | prim::UNDEF) != 0 && !wrong;
            let holder = match (&s.verdict, set, s.holder_class, s.target_fns.as_slice()) {
                _ if other_prim => None,
                (perry_wpfacts::Verdict::AccessorSet, true, Some(cid), &[(m, f)])
                | (perry_wpfacts::Verdict::AccessorGet, false, Some(cid), &[(m, f)]) => pf
                    .module_paths
                    .get(m as usize)
                    .and_then(|p| {
                        let member = if set { Member::Set } else { Member::Get };
                        holder_symbol(p, cid, f, &s.key, member)
                    })
                    .map(|(sym, _)| (cid, sym, nullish)),
                _ => None,
            };
            // A site is (module, start, kind): a compound's GetValue
            // is never an ordinary read's record, nor the reverse.
            let kind = match s.access {
                perry_wpfacts::derive::Access::Set { .. } => perry_codegen::AccessorKind::Set,
                perry_wpfacts::derive::Access::UpdateGet => perry_codegen::AccessorKind::UpdateGet,
                perry_wpfacts::derive::Access::Read => perry_codegen::AccessorKind::Get,
            };
            let map = out.accessors.rows_mut();
            let at = (s.byte_offset, s.key.clone(), kind);
            match holder {
                Some(h) if !refused.contains(&at) => {
                    if *map.entry(at.clone()).or_insert_with(|| h.clone()) != h {
                        map.remove(&at);
                        refused.insert(at);
                    }
                }
                _ => {
                    map.remove(&at);
                    refused.insert(at);
                }
            }
        }
    }
    let Some(mb) = pf.bindings_for(path) else {
        return out;
    };
    for (id, params, expression) in &mb.numeric_functions {
        out.numeric_functions.insert(
            *id,
            perry_codegen::FactsNumericFunction {
                params: params.clone(),
                expression: perry_codegen::FactsNumericExpr::from_hir(expression)
                    .expect("validated numeric expression"),
            },
        );
    }
    let stable = pf.stable_classes();
    let recv = |b: &perry_wpfacts::BindingFacts| -> Option<FactsRecv> {
        let class_ids: Vec<u32> = b
            .class_ids
            .iter()
            .copied()
            .filter(|c| stable.contains_key(c))
            .collect();
        if class_ids.is_empty() {
            return None;
        }
        let checked = !unchecked
            && (b.other
                || class_ids.len() != b.class_ids.len()
                || b.prims & !(prim::NULL | prim::UNDEF) != 0);
        Some(FactsRecv {
            class_ids,
            nullable: b.prims & (prim::NULL | prim::UNDEF) != 0,
            checked,
        })
    };
    // FVA: the bodies a binding or a field holds, when every one is a plain
    // body of this module. Interpreted code needs no guard here (decision
    // 150): a value it can hand a binding is TOP there, and then the binding
    // has no bodies.
    let bodies = |bs: &[perry_wpfacts::BodyRef]| -> Vec<FactsBody> {
        if bs.is_empty()
            || !bs.iter().all(|b| {
                b.plain && pf.module_paths.get(b.module as usize).map(String::as_str) == Some(path)
            })
        {
            return Vec::new();
        }
        bs.iter()
            .map(|b| FactsBody {
                func_id: b.func_id,
                params: b.params,
                closure: b.closure,
            })
            .collect()
    };
    out.new_classes.extend(mb.new_classes.iter().copied());
    out.constructed.extend(mb.constructed.iter().copied());
    for (offset, iv) in &mb.call_arg_ranges {
        out.call_arg_ranges.insert(*offset, iv.clone());
    }
    out.number_calls.extend(mb.number_calls.iter().copied());
    out.call_kinds
        .extend(mb.call_kinds.iter().map(|&(o, e, k)| ((o, e), k)));
    out.number_element_reads
        .extend(mb.number_element_reads.iter().copied());
    out.int32_element_reads
        .extend(mb.int32_element_reads.iter().copied());
    out.element_floors.extend(mb.element_floors.iter().copied());
    out.zero_absorbs.extend(
        mb.zero_absorbs
            .iter()
            .map(|&(offset, op, nest, mask)| ((offset, op, nest), mask)),
    );
    out.const_numbers.extend(mb.const_numbers.iter().copied());
    out.element_keys.extend(mb.element_keys.iter().copied());
    out.key_signs.extend(mb.key_signs.iter().copied());
    out.wide_keys.extend(mb.wide_keys.iter().copied());
    out.inbounds_stores
        .extend(mb.inbounds_stores.iter().copied());
    out.inbounds_reads.extend(mb.inbounds_reads.iter().copied());
    out.rest_reads.extend(mb.rest_reads.iter().copied());
    out.rest_writes.extend(mb.rest_writes.iter().copied());
    out.rest_births.extend(mb.rest_births.iter().copied());
    out.rest_reserves.extend(mb.rest_reserves.iter().copied());
    out.list_capacities
        .extend(mb.list_capacities.iter().copied());
    out.rest_pushes.extend(mb.rest_pushes.iter().copied());
    out.fill_push_recvs
        .extend(mb.fill_push_recvs.iter().copied());
    out.fill_births.extend(mb.fill_births.iter().copied());
    out.rest_lane_reads
        .extend(mb.rest_lane_reads.iter().copied());
    // VR-4b: the record arrays. Their record's layout is
    // this module's (wpfacts rejects a record array held in another
    // module); without it codegen refuses the module.
    {
        let mut layout = |r: u32| {
            if let Some(l) = record_layout(pf, path, r) {
                out.record_layouts.insert(r, l);
            }
            r
        };
        for (id, r) in &mb.record_array_locals {
            out.record_array_locals.insert(*id, layout(*r));
        }
        for (at, k, r) in &mb.record_array_reads {
            out.record_array_reads.insert((*at, k.clone()), layout(*r));
        }
        for (id, r) in &mb.record_array_birth_locals {
            out.record_array_birth_locals.insert(*id, layout(*r));
        }
        for (at, r) in &mb.record_array_birth_stores {
            out.record_array_birth_stores.insert(*at, layout(*r));
        }
        for (c, k, r) in &mb.record_array_birth_fields {
            out.record_array_birth_fields
                .insert((*c, k.clone()), layout(*r));
        }
    }
    let rep = |r: &perry_wpfacts::Rep| facts_rep(*r);
    for (id, sig) in &mb.signatures {
        // VR-3b: a Record slot whose layout this module
        // lowers (`record_layout`: the literal is born here).
        let mut record = |r: &perry_wpfacts::Rep| match r {
            perry_wpfacts::Rep::Record(r) => {
                let layout = record_layout(pf, path, r.tmpl)?;
                out.record_layouts.insert(r.tmpl, layout);
                Some(perry_codegen::FactsRecRep {
                    tmpl: r.tmpl,
                    opt: r.opt,
                })
            }
            _ => None,
        };
        let mut record_params: Vec<_> = sig.params.iter().map(&mut record).collect();
        if record_params.iter().all(Option::is_none) {
            record_params.clear();
        }
        let record_ret = record(&sig.ret);
        let sig = perry_codegen::FactsSignature {
            params: sig.params.iter().map(rep).collect(),
            ranges: sig.ranges.clone(),
            ret: rep(&sig.ret),
            this_class: sig.this_class,
            zero_tol: sig.zero_tol.clone(),
            ret_zero_tol: sig.ret_zero_tol,
            record_params,
            record_ret,
        };
        // A signature whose every slot is Boxed here (a record this
        // module does not lower) is none.
        if sig.record_ret.is_none()
            && sig.record_params.is_empty()
            && sig.this_class.is_none()
            && sig.ret.encoding() == perry_codegen::FactsEnc::Boxed
            && sig
                .params
                .iter()
                .all(|r| r.encoding() == perry_codegen::FactsEnc::Boxed)
        {
            continue;
        }
        out.signatures.insert(*id, sig);
    }
    // Same-module typed calls only.
    let module_index = pf.module_paths.iter().position(|p| p == path);
    for (offset, (callee_module, func_id)) in &mb.typed_calls {
        if Some(*callee_module as usize) == module_index {
            out.typed_calls.insert(*offset, *func_id);
        }
    }
    for (offset, c) in &mb.field_read_calls {
        let default = match &c.default {
            None => None,
            Some(perry_wpfacts::FieldReadDefault::Number(bits)) => Some(*bits),
            // Codegen applies a Number default only.
            Some(_) => continue,
        };
        out.field_read_calls.insert(
            *offset,
            perry_codegen::FactsFieldReadCall {
                field: c.field.clone(),
                index_arg: c.index_arg,
                default,
                element_offset: c.element_offset,
                field_offset: c.field_offset,
                in_floor: c.array.filter(|_| c.in_floor).map(|r| r.floor),
                rest: c.rest,
            },
        );
    }
    if element_reads_enabled() {
        for (offset, r) in &mb.element_reads {
            out.element_reads.insert(
                *offset,
                perry_codegen::FactsElementRead {
                    len: r.len,
                    key_in_bounds: r.key_in_bounds,
                },
            );
        }
    }
    // Method sites (wpfacts `method_sites`): no typed-array receiver fact
    // with `PERRY_FACTS_TYPED_ARRAY_SITES=0`, no Array-member fact with
    // `PERRY_FACTS_ARRAY_METHOD_SITES=0`, none when interpreted code can
    // run. Two records under one key hold a fact only when both do.
    for (site, key, flags) in &mb.method_sites {
        out.method_sites
            .rows_mut()
            .entry((*site, key.clone()))
            .and_modify(|f| *f &= *flags)
            .or_insert(*flags);
    }
    if perry_codegen::verify_facts::enabled() {
        let kinds = mb.value_kinds.iter();
        out.value_kinds
            .extend(kinds.map(|(at, key, kinds)| ((*at, key.clone()), *kinds)));
    }
    // Quiet sites (wpfacts `quiet_sites`): empty with
    // `PERRY_FACTS_QUIET_SITES=0`, and when interpreted code can run.
    let quiet = perry_wpfacts::quiet_sites_enabled();
    if quiet {
        out.quiet_reads.extend(mb.quiet_reads.iter().cloned());
        out.quiet_elements.extend(mb.quiet_elements.iter().copied());
        out.quiet_ta_store_keys
            .extend(mb.quiet_ta_store_keys.iter().copied());
        out.numeric_ta_store_keys
            .extend(mb.numeric_ta_store_keys.iter().copied());
        out.ta_key_miss.extend(mb.ta_key_miss.iter().copied());
        out.primitive_reads
            .extend(mb.primitive_reads.iter().cloned());
        out.primitive_elements
            .extend(mb.primitive_elements.iter().copied());
    }
    // Typed-array element sites (wpfacts `ta_elements`, R-TA-SITE): empty
    // with `PERRY_FACTS_TA_ELEMENTS=0`.
    if perry_wpfacts::ta_elements_enabled() {
        out.ta_elements.extend(mb.ta_elements.iter().copied());
        out.ta_view_elements
            .extend(mb.ta_view_elements.iter().copied());
    }
    // R-SITE-ARR-NULLISH (wpfacts `site_reps`): empty with
    // `PERRY_FACTS_SITE_ARR_REPS=0`.
    if perry_wpfacts::site_arr_reps_enabled() {
        for (offset, rep, nullish) in &mb.site_arr_reps {
            if let perry_codegen::FactsRep::Arr(r) = facts_rep(perry_wpfacts::Rep::Arr(*rep)) {
                out.site_arr_reps.insert(*offset, (r, *nullish));
            }
        }
    }
    // R-TOINT-USES (wpfacts `toint_uses`).
    out.toint32_inputs.extend(mb.toint_locals.iter().copied());
    for (id, b) in &mb.locals {
        if b.await_site {
            let sabotage = pf.sabotage.as_deref() == Some("awaitsite");
            if sabotage || !b.top {
                let mut claim = if sabotage {
                    perry_codegen::FactsResume::default()
                } else {
                    perry_codegen::FactsResume {
                        primitives: b.prims,
                        classes: b.class_ids.clone(),
                        other: b.other,
                        interval: b.int_range,
                        zero_tol: b.zero_tol,
                    }
                };
                if pf.sabotage.as_deref() == Some("awaitsite-class") {
                    // Classes 1 and 2 of a program, exchanged.
                    claim.classes.iter_mut().for_each(|c| *c ^= 3);
                }
                out.resume_inputs.insert(*id, claim);
            }
        }
        if let Some(o) = &b.indexed_owner {
            out.indexed_owners.insert(
                *id,
                perry_codegen::FactsIndexedOwner {
                    kind: o.kind,
                    min_len: o.min_len,
                    exact_len: o.exact_len,
                    fixed_len: o.fixed_len,
                    // Of this module; `module_options` keeps it for the entry.
                    entry_born: o.birth_module.as_deref() == Some(path),
                    allocations: o.allocations.clone(),
                    named: o.named,
                },
            );
        }
        // Negative controls of the indexed-owner region's checks: `ownerkind`
        // claims another element kind for every owner, `ownersep` an
        // allocation of its own for every binding, `ownerexact` the minimum
        // length as the exact one.
        if let Some(o) = out.indexed_owners.get_mut(id) {
            match std::env::var("PERRY_FACTS_SABOTAGE").as_deref() {
                Ok("ownerkind") => o.kind ^= 1,
                Ok("ownersep") => o.allocations = vec![format!("ownersep#{id}")],
                Ok("ownerexact") => o.exact_len = Some(o.min_len),
                _ => {}
            }
        }
        // A Number or `undefined` and nothing else (the negative control
        // `undefnum` claims it for anything that may be a Number).
        if b.prims & prim::NUM != 0
            && (!b.other && b.class_ids.is_empty() && b.prims & !(prim::NUM | prim::UNDEF) == 0
                || std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("undefnum"))
        {
            out.undef_number_inputs.insert(*id);
        }
        if !b.other && b.class_ids.is_empty() && b.prims == prim::NUM | prim::UNDEF {
            if let Some(range) = b.int_range {
                out.undef_integer_ranges.insert(*id, range);
            }
        }
        // The negative control `numinput` claims a Number binding for
        // anything that may hold a Number.
        if b.prims & prim::NUM != 0
            && std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("numinput")
        {
            out.number_inputs.insert(*id);
        }
        if !b.other && b.class_ids.is_empty() && b.prims == prim::NUM {
            out.number_inputs.insert(*id);
            if let Some(range) = b.int_range {
                out.integer_ranges.insert(*id, range);
            }
            // R-KEY-INTEGRAL: an interval proof says every value is an
            // integer, finite, also where a bound lies past 2^53. Inside
            // that the int32 and i64 key lanes and the integer webs already
            // serve the binding (the negative control `integralkey` claims
            // it for every Number binding).
            const SAFE: i64 = 1 << 53;
            if b.int_range.is_some_and(|(lo, hi)| lo < -SAFE || hi > SAFE)
                || std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("integralkey")
            {
                out.integral_inputs.insert(*id);
            }
            // A Number binding whose interval proof lies in the int32
            // range: every value it holds is an int32 (never -0).
            if b.int_range
                .is_some_and(|(lo, hi)| lo >= i64::from(i32::MIN) && hi <= i64::from(i32::MAX))
            {
                out.int32_inputs.insert(*id);
                if let Some(range) = b.int_range {
                    out.int32_ranges.insert(*id, range);
                }
                if b.zero_tol {
                    out.zero_tolerant_locals.insert(*id);
                }
                if b.int_range.is_some_and(|(lo, _)| lo >= 0) {
                    out.nonneg_int32_inputs.insert(*id);
                }
            }
        }
        // An integer web's wide member: its interval is the proof the i64
        // slot rests on (`perry_codegen` `expr::int64_local`).
        if b.rep == perry_wpfacts::Rep::I64 {
            if let Some(range) = b.int_range {
                out.int64_ranges.insert(*id, range);
            }
            if b.zero_tol {
                out.zero_tolerant_locals.insert(*id);
            }
        }
        out.local_reps.insert(*id, facts_rep(b.rep));
        // VR-3a: a binding of one admitted value record is
        // its fields by value (`perry_codegen::value_records`). The
        // template's literal must be born in this module (its class is
        // this module's, or it stays an `Expr::Object`).
        if let perry_wpfacts::Rep::Record(r) = b.rep {
            if let Some(layout) = record_layout(pf, path, r.tmpl) {
                out.record_layouts.insert(r.tmpl, layout);
                out.record_locals.insert(
                    *id,
                    perry_codegen::FactsRecRep {
                        tmpl: r.tmpl,
                        opt: r.opt,
                    },
                );
            }
        }
        if b.length_number {
            out.length_number_inputs.insert(*id);
        }
        // R-ARGS-REP: the facts pick the birth-word read arm. The negative
        // control `argsrep` drops the pick (the code is the generic site).
        if b.args_only && std::env::var("PERRY_FACTS_SABOTAGE").as_deref() != Ok("argsrep") {
            out.arguments_locals.insert(*id);
        }
        if let Some(n) = b.const_length {
            out.const_length_inputs.insert(*id, n);
        }
        if b.immutable_array {
            out.immutable_arrays.insert(*id);
        }
        if b.booleans {
            out.boolean_locals.insert(*id);
        }
        if b.nullish_booleans {
            out.nullish_boolean_locals.insert(*id);
        }
        // R-TYPEOF-SET: `typeof` of a read is a tag test. The negative
        // control `typeof` claims plain objects for every local that holds
        // a value at all (its primitives as they are).
        match b.typeof_kinds {
            Some(prims) => {
                out.typeof_locals.insert(*id, prims);
            }
            None if pf.sabotage.as_deref() == Some("typeof")
                && (b.prims != 0 || b.other || !b.class_ids.is_empty()) =>
            {
                out.typeof_locals
                    .insert(*id, b.prims & perry_wpfacts::model::prim::ALL);
            }
            None => {}
        }
        if b.stable_length {
            out.stable_length_locals.insert(*id, b.stable_front);
        }
        if b.named_length {
            out.named_length_locals.insert(*id);
        }
        // A primitive and no object at all: an operator converts
        // nothing of it (`perry_codegen` `quiet`).
        // The negative control `quiet` claims it for every local.
        if quiet
            && (!b.other && b.class_ids.is_empty() && b.prims != 0
                || pf.sabotage.as_deref() == Some("quiet"))
        {
            out.primitive_locals.insert(*id);
        }
        if let Some(c) = &b.const_elems {
            out.const_arrays.insert(*id, c.clone());
        }
        if let Some(r) = recv(b) {
            out.locals.insert(*id, r);
        }
        let fs = bodies(&b.bodies);
        if !fs.is_empty() {
            out.local_bodies.insert(*id, fs);
        }
        if b.generator_source {
            out.generator_sources.insert(*id);
        }
        if let Some(cid) = b.class_object {
            out.local_classes.insert(*id, cid);
        }
    }
    // ONCHG2: the named method calls proven to call one of a closed set of
    // compiled closures / declarations of this module (`T0Mono` / `T0Set`
    // whose `target_bodies` is the set): the value the member read gives is
    // one of them (13.3.6.2), so the call runs that body with the function
    // object as its environment and the receiver as `this` (10.2.1). The
    // bodies of every record at an offset are joined (each record bounds its
    // own evaluations); a record proving less leaves the offset out. A
    // receiver that may be a primitive, `undefined`, `null` or top keeps the
    // site (no nullish arm here). Interpreted code may write any member
    // (decision 150): as the method calls, only without the guard word.
    if let Some(module) = pf.module_paths.iter().position(|p| p == path) {
        let mut refused: std::collections::BTreeSet<(u32, String)> = Default::default();
        for s in pf
            .sites
            .iter()
            .filter(|s| s.module as usize == module && s.is_call)
        {
            let at = (s.byte_offset, s.key.clone());
            let fs = match s.verdict {
                perry_wpfacts::Verdict::T0Mono | perry_wpfacts::Verdict::T0Set
                    if s.receiver_prims == 0 && !s.top =>
                {
                    bodies(&s.target_bodies)
                }
                _ => Vec::new(),
            };
            if fs.is_empty() || refused.contains(&at) {
                out.late_call_bodies.rows_mut().remove(&at);
                refused.insert(at);
                continue;
            }
            let e = out.late_call_bodies.rows_mut().entry(at).or_default();
            e.extend(fs);
            e.sort();
            e.dedup();
        }
    }
    // The method calls closed over declared methods; a record proving less
    // leaves its offset out.
    if let Some(module) = pf.module_paths.iter().position(|p| p == path) {
        let mut refused: std::collections::BTreeSet<(u32, String)> = Default::default();
        for s in pf
            .sites
            .iter()
            .filter(|s| s.module as usize == module && s.is_call)
        {
            let at = (s.byte_offset, s.key.clone());
            if s.closed_methods && !refused.contains(&at) {
                out.closed_methods.insert(at);
            } else {
                out.closed_methods.remove(&at);
                refused.insert(at);
            }
        }
        // POLYCALL2: per receiver class the holder's method symbol; every
        // record at the offset must name the same bodies, every body a
        // symbol, or the offset has none. R-ABSENT-ARM: and the same classes
        // that lack the method.
        let mut refused: std::collections::BTreeSet<(u32, String)> = Default::default();
        for s in pf
            .sites
            .iter()
            .filter(|s| s.module as usize == module && s.is_call)
        {
            let at = (s.byte_offset, s.key.clone());
            if refused.contains(&at) {
                continue;
            }
            const NULLISH: u16 =
                perry_wpfacts::model::prim::NULL | perry_wpfacts::model::prim::UNDEF;
            let nullish =
                (!s.top && s.receiver_prims & !NULLISH == 0).then_some(s.receiver_prims != 0);
            let named: Option<Vec<(u32, String, perry_codegen::DirectAbi)>> = (!s
                .class_targets
                .is_empty())
            .then(|| {
                s.class_targets
                    .iter()
                    .map(|t| {
                        pf.module_paths
                            .get(t.module as usize)
                            .and_then(|p| {
                                holder_symbol(p, t.holder, t.function, &s.key, Member::Method)
                            })
                            .map(|(symbol, abi)| (t.class, symbol, abi))
                    })
                    .collect()
            })
            .flatten();
            match (named, out.class_method_calls.get_mut(&at)) {
                (Some(targets), None) => {
                    let call = perry_codegen::ClassMethodCall {
                        nullish,
                        targets,
                        absent: s.class_absent.clone(),
                    };
                    out.class_method_calls.insert(at, call);
                }
                (Some(n), Some(prev)) if prev.targets == n && prev.absent == s.class_absent => {
                    prev.nullish = prev.nullish.zip(nullish).map(|(a, b)| a || b);
                }
                _ => {
                    out.class_method_calls.rows_mut().remove(&at);
                    refused.insert(at);
                }
            }
        }
    }
    // FVA 3.4: every class's constant statics (a static call names its class
    // by id, which may be another module's).
    for t in &pf.templates {
        if let (Some(cid), false) = (t.class_id, t.statics.is_empty()) {
            out.class_statics.insert(cid, t.statics.clone());
        }
    }
    for (id, b) in &mb.this_of {
        if let Some(r) = recv(b) {
            out.this_of.insert(*id, r);
        }
    }
    // Holder facts: the prefix-stable classes a definite data field holds
    // (a reserved key may still be absent: no field-class fact),
    // when it holds nothing else but null/undefined (no ⊤, function,
    // builtin, other primitive, literal or class without stable facts).
    // The field kind is the join over every unit's stores, so per unit it
    // is never stronger than whole.
    let holder_classes = |f: &perry_wpfacts::FieldFacts| -> Option<(Vec<u32>, bool)> {
        let k = &f.kind;
        if f.declared
            || f.reserved
            || !f.definite
            || !f.data_field
            || k.top
            || k.funcs != 0
            || k.builtin_objs != 0
            || k.objs.is_empty()
            || k.prims & !(prim::NULL | prim::UNDEF) != 0
        {
            return None;
        }
        let ids = pf.classes_of(k)?;
        if ids.is_empty() || !ids.iter().all(|c| stable.contains_key(c)) {
            return None;
        }
        Some((ids, k.prims != 0))
    };
    // Step 5b: a typed body's entry check proves a class set for a
    // parameter no binding fact covers, so every prefix-stable class's
    // layout facts are visible, not only those of classes some binding holds.
    for (&cid, &t) in &stable {
        // LAYOUT2: the parent chain every template of the class has (a
        // family's direct access checks its family chain against it).
        let mut ancestors = t.ancestors.clone();
        if pf
            .templates
            .iter()
            .any(|o| o.class_id == Some(cid) && o.ancestors != t.ancestors)
        {
            ancestors.push(u32::MAX);
        }
        if !ancestors.is_empty() {
            out.class_ancestors.insert(cid, ancestors);
        }
        let fields = t
            .fields
            .iter()
            // A private field's row is not codegen's: codegen finds a
            // private field by its completed shape (#11791), and its view
            // looks a public key up by spelling (`ElisionFacts::field`).
            .filter(|f| (f.definite || f.declared || f.reserved) && f.data_field && !f.private)
            .filter_map(|f| {
                let (classes, nullable) = holder_classes(f).unwrap_or_default();
                if f.zero_tol {
                    out.zero_tolerant_fields.insert((cid, f.key.clone()));
                }
                if f.rest {
                    out.rest_keys.insert(f.key.clone());
                }
                // Interpreted code can store anything.
                if f.booleans {
                    out.boolean_fields.insert((cid, f.key.clone()));
                }
                if f.nullish_booleans {
                    out.nullish_boolean_fields.insert((cid, f.key.clone()));
                }
                Some(FactsField {
                    classes,
                    nullable,
                    fns: bodies(&f.fns),
                    key: f.key.clone(),
                    slot: f.slot?,
                    readonly: f.readonly,
                    kind_mask: f.kind.mask(),
                    ta_stable: f.ta_stable,
                    ta_kind: f.ta_kind,
                    declared: f.declared,
                    reserved: f.reserved,
                    adds_past_hole: f.adds_past_hole,
                    cedes_slot: f.cedes_slot,
                    rep: facts_rep(f.rep),
                    rest: f.rest,
                })
            })
            .collect();
        out.classes.insert(
            cid,
            FactsClass {
                display: t.display.clone(),
                fixed_layout: t.fixed_layout,
                fields,
                absent: t
                    .fields
                    .iter()
                    .filter(|f| f.absent && !f.private)
                    .map(|f| f.key.clone())
                    .collect(),
            },
        );
    }
    out
}

/// NXETAG1: the TRUNC-ONLY locals of module `path` (`perry_wpfacts`
/// `trunc_locals`): the facts describe the program in which each of their
/// writes is `| 0`, so the driver makes it that program
/// (`perry_hir::trunc_writes`) whenever the facts exist. The rewrite is exact
/// whether or not codegen reads the facts: in it every read of such a local
/// sees the same values.
pub(crate) fn trunc_locals(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeSet<u32> {
    let Some(pf) = pf else {
        return BTreeSet::new();
    };
    if pf.stats.aborted {
        return BTreeSet::new();
    }
    pf.bindings_for(&path.display().to_string())
        .map(|mb| mb.trunc_locals.iter().copied().collect())
        .unwrap_or_default()
}

/// The for-of loops of module `path` over a source annotated `Map` or `Set`
/// (source offsets) that walk the collection by index
/// (`perry_wpfacts` `collection_walks`). Empty under the same conditions as
/// [`namespace_pair_proven`].
pub(crate) fn index_walks(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeSet<u32> {
    let Some(pf) = pf else {
        return BTreeSet::new();
    };
    if !elide_enabled() || pf.stats.aborted {
        return BTreeSet::new();
    }
    pf.bindings_for(&path.display().to_string())
        .map(|mb| mb.collection_walks.iter().copied().collect())
        .unwrap_or_default()
}

/// Every import name the facts prove to be one `const` of another module is
/// read as that module's global (`perry_hir::imported_globals`).
pub(crate) fn link_imported_consts(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    modules: &mut perry_hir::ModuleMap,
) {
    let Some(pf) = pf else { return };
    if pf.stats.aborted || !elide_enabled() {
        return;
    }
    let paths: Vec<PathBuf> = modules.keys().cloned().collect();
    for path in paths {
        let Some(mb) = pf.bindings_for(&path.display().to_string()) else {
            continue;
        };
        let mut ids = std::collections::HashMap::new();
        let mut globals = Vec::new();
        for c in &mb.imported_consts {
            let Some(from) = modules.get(Path::new(&c.module)) else {
                continue;
            };
            let ty = from.init.iter().find_map(|s| match s {
                perry_hir::Stmt::Let { id, ty, .. } if *id == c.origin => Some(ty),
                _ => None,
            });
            let Some(ty) = ty else { continue };
            ids.insert(c.local.clone(), c.id);
            globals.push(perry_hir::imported_globals::ImportedGlobal {
                id: c.id,
                module: from.name.clone(),
                origin: c.origin,
                ty: perry_hir::imported_globals::portable_type(ty),
            });
        }
        let module = modules.get_mut(&path).expect("path is a key");
        if perry_hir::imported_globals::link_imports(module, &ids) > 0 {
            module.imported_globals = globals;
        }
    }
}

/// MATHC1: the namespace pair offsets of module `path` whose generic call is
/// proven to read the original builtin ([`perry_wpfacts::native_member_calls_of`]). Empty
/// without the facts, past their bounds, with the checks kept
/// (`PERRY_FACTS_ELIDE=0`): every pair is then its generic call. Interpreted
/// code writes no namespace member (INTERP PREMISE, owner 2026-11-29).
pub(crate) fn namespace_pair_proven(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeSet<u32> {
    let Some(pf) = pf else {
        return BTreeSet::new();
    };
    let key = path.display().to_string();
    if !elide_enabled() || pf.stats.aborted {
        return BTreeSet::new();
    }
    match pf.module_paths.iter().position(|p| *p == key) {
        Some(module) => perry_wpfacts::native_member_calls_of(pf, module, namespace_pairs_on()),
        None => BTreeSet::new(),
    }
}

/// MATHC5: the value calls of module `path` (call byte offset to member `m`)
/// whose callee the solve proves to be exactly the original `Math.<m>`
/// (`Verdict::IntrinsicCall`: the callee set is that one builtin function;
/// `IntrinsicCallee::Exact`: no source left a value out, no unknown code
/// holds the realm, no write reaches the member) and whose native the realm
/// declares `this = ignored` (its algorithm never reads `this`). Each such
/// call takes the intrinsic of `Math.<m>(args…)` (`namespace_pairs`). Empty
/// under the same conditions as [`namespace_pair_proven`].
pub(crate) fn alias_intrinsic_calls(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeMap<u32, String> {
    use perry_wpfacts::derive::IntrinsicCallee;
    let Some(pf) = pf else {
        return BTreeMap::new();
    };
    if !elide_enabled() || pf.stats.aborted {
        return BTreeMap::new();
    }
    let key = path.display().to_string();
    let Some(module) = pf.module_paths.iter().position(|p| *p == key) else {
        return BTreeMap::new();
    };
    let mut out: BTreeMap<u32, Option<String>> = BTreeMap::new();
    for s in pf
        .sites
        .iter()
        .filter(|s| s.module as usize == module && s.is_call && s.key == "()")
    {
        let member = match (&s.verdict, &s.intrinsic_callee) {
            (perry_wpfacts::Verdict::IntrinsicCall, Some(IntrinsicCallee::Exact(name)))
                if perry_wpfacts::native_effects::this_ignored(name) =>
            {
                name.strip_prefix("Math.").map(str::to_owned)
            }
            _ => None,
        };
        // Every site at the offset must agree (a site per function copy).
        let slot = out.entry(s.byte_offset).or_insert_with(|| member.clone());
        if *slot != member {
            *slot = None;
        }
    }
    out.into_iter().filter_map(|(o, m)| Some((o, m?))).collect()
}

/// MATHC3: the function ids of module `path` whose bodies the program never
/// runs (`BodyReach::inactive`: the solve completed, activation classified
/// the body and no path reaches it; the predicate the dead-body removal
/// reads). A namespace pair in one takes its intrinsic arm, the HIR a build
/// without the pair has. Empty under the same conditions as
/// [`namespace_pair_proven`] and when reach is incomplete.
pub(crate) fn namespace_pair_inactive(
    pf: &Option<Arc<perry_wpfacts::ProgramFacts>>,
    path: &Path,
) -> BTreeSet<u32> {
    let Some(pf) = pf else {
        return BTreeSet::new();
    };
    if !elide_enabled() || pf.stats.aborted {
        return BTreeSet::new();
    }
    let key = path.display().to_string();
    let reach = &pf.body_reach;
    reach
        .seen
        .iter()
        .filter(|b| b.0 == key && b.1 != u32::MAX && b.2.is_empty() && reach.inactive(b))
        .map(|b| b.1)
        .collect()
}

/// MATHC1: with the whole-program facts on every
/// direct builtin namespace call is lowered as the pair whose one arm the
/// call site's verdict picks; `PERRY_NS_PAIRS=0` keeps the old lowering.
/// GUARDS3: per class id, what a program write may give its instances or
/// its prototype (wpfacts `shadow_writes`), for codegen's prototype-census
/// binding sites: a chain none of them reaches needs no shadow-bit test.
/// `None` (every site keeps its tests) without whole-program facts or
/// with elision off. `PERRY_FACTS_SABOTAGE=
/// shadow-unwritten` claims every class the solver saw unwritten.
pub(crate) fn shadow_writes(
    pf: Option<&perry_wpfacts::ProgramFacts>,
) -> Option<perry_codegen::ProgramShadowWrites> {
    let pf = pf?;
    if !elide_enabled() || pf.stats.aborted {
        return None;
    }
    if pf.sabotage.as_deref() == Some("shadow-unwritten") {
        return Some(perry_codegen::ProgramShadowWrites {
            classes: pf
                .shadow_writes
                .keys()
                .map(|&cid| (cid, Default::default()))
                .collect(),
            ..Default::default()
        });
    }
    let classes = pf
        .shadow_writes
        .iter()
        .map(|(&cid, w)| {
            let w = perry_codegen::ClassShadowWrites {
                inst_names: w.inst_names.clone(),
                inst_top: w.inst_top,
                inst_num: w.inst_num,
                inst_any: w.inst_any.clone(),
                proto_names: w.proto_names.clone(),
                proto_top: w.proto_top,
                proto_num: w.proto_num,
                proto_any: w.proto_any.clone(),
                proto_relinked: w.proto_relinked.clone(),
            };
            (cid, w)
        })
        .collect();
    Some(perry_codegen::ProgramShadowWrites {
        classes,
        top: pf.shadow_lists.top.clone(),
        num: pf.shadow_lists.num.clone(),
    })
}

/// GUARDS1 class 2: the program-wide array chain facts codegen's inline
/// element and method guards read (`perry_codegen::
/// set_program_array_chain_facts`): `.0` the default chain's index bit
/// needs no test (DEC 250 locks index adds and relinks of
/// `%Array.prototype%`/`%Object.prototype%`; a relinked array carries its own
/// `GC_ARRAY_CUSTOM_PROTO` bit, which stays tested), claimed for a
/// whole-program facts build; `.1` neither prototype is ever modified
/// (wpfacts `array_methods_written`; interpreted code writes neither), so the
/// `ARRAY_METHODS_MODIFIED` bit needs no test either.
/// `PERRY_FACTS_SABOTAGE=array-chain-unwritten` claims both.
pub(crate) fn array_chain_facts(pf: Option<&perry_wpfacts::ProgramFacts>) -> (bool, bool) {
    let Some(pf) = pf else {
        return (false, false);
    };
    if pf.sabotage.as_deref() == Some("array-chain-unwritten") {
        return (true, true);
    }
    let index = !pf.stats.aborted;
    // INTERP PREMISE (owner 2026-11-29): interpreted code modifies neither prototype.
    let methods = index && pf.array_methods_written.is_none();
    (index, methods)
}

pub(crate) fn namespace_pairs_on() -> bool {
    perry_wpfacts::enabled_from_env() && std::env::var("PERRY_NS_PAIRS").as_deref() != Ok("0")
}

/// The directories compiler-generated modules (the CommonJS support module,
/// script strings, native ESM namespaces) are written to: `<cache dir>/
/// synthetic-modules`, as given and canonical (the modules are keyed by their
/// canonical path).
fn synthetic_module_dirs(cache_dir: &Path) -> Vec<Vec<u8>> {
    let dir = cache_dir.join("synthetic-modules");
    let mut dirs = Vec::new();
    if let Ok(canonical) = dir.canonicalize() {
        dirs.push(canonical);
    }
    dirs.push(dir);
    dirs.dedup();
    dirs.iter()
        .map(|d| d.to_string_lossy().into_owned().into_bytes())
        .collect()
}

/// A synthetic module's name is its file under the cache dir, so the same
/// program dumped from two cache dirs would differ in every line naming one.
/// The dump names it relative to the cache dir instead (the file name is a
/// hash of the entry, stable across cache dirs).
fn stable_synthetic_paths(mut bytes: Vec<u8>, synthetic: &[Vec<u8>]) -> Vec<u8> {
    const STABLE: &[u8] = b"<cache-dir>/synthetic-modules";
    for dir in synthetic {
        if dir.is_empty() {
            continue;
        }
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i..].starts_with(dir) {
                out.extend_from_slice(STABLE);
                i += dir.len();
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        bytes = out;
    }
    bytes
}

/// The streamed per-unit diagnostics go through the same rewrite.
struct StableDump<'a, W: std::io::Write> {
    inner: W,
    synthetic: &'a [Vec<u8>],
}

impl<W: std::io::Write> std::io::Write for StableDump<'_, W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.write_all(buf)?;
        Ok(buf.len())
    }
    fn write_all(&mut self, buf: &[u8]) -> std::io::Result<()> {
        self.inner
            .write_all(&stable_synthetic_paths(buf.to_vec(), self.synthetic))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod count_tests {
    use super::parse_count;

    #[test]
    fn a_bound_parses_digits_and_scientific_notation_or_is_refused() {
        assert_eq!(parse_count("1000000000"), Some(1_000_000_000));
        assert_eq!(parse_count("1_000_000_000"), Some(1_000_000_000));
        assert_eq!(parse_count("1e10"), Some(10_000_000_000));
        assert_eq!(parse_count("2.5E9"), Some(2_500_000_000));
        assert_eq!(parse_count("1e+3"), Some(1000));
        assert_eq!(parse_count("0"), Some(0));
        assert_eq!(parse_count("1.50e1"), Some(15));
        assert_eq!(parse_count("1.5e0"), None);
        assert_eq!(parse_count("1e-3"), None);
        assert_eq!(parse_count("-5"), None);
        assert_eq!(parse_count("1e30"), None);
        assert_eq!(parse_count("ten"), None);
        assert_eq!(parse_count("e9"), None);
    }
}

#[cfg(test)]
mod stable_dump_tests {
    use super::*;

    #[test]
    fn the_cache_dir_is_not_part_of_a_synthetic_module_name() {
        let a = synthetic_module_dirs(Path::new("/tmp/c-a"));
        let b = synthetic_module_dirs(Path::new("/var/x/c-b"));
        let line =
            |d: &str| format!("M 3 {d}/synthetic-modules/perry-cjs-00ff.mjs\nF /src/app.ts\n");
        let na = stable_synthetic_paths(line("/tmp/c-a").into_bytes(), &a);
        let nb = stable_synthetic_paths(line("/var/x/c-b").into_bytes(), &b);
        assert_eq!(na, nb);
        assert!(
            String::from_utf8(na)
                .unwrap()
                .contains("<cache-dir>/synthetic-modules/perry-cjs-00ff.mjs")
        );
    }
}

#[cfg(test)]
#[path = "program_facts/outlined_tests.rs"]
mod outlined_tests;

/// Borrow ordinary modules; reconstruct only outlined module entries.
/// Dead-code elimination (`dynamic_reach`): the dynamic `import()` /
/// `require(expr)` specifiers a body that can run holds, by the whole
/// program's activation pass over `modules`, as (module path, specifier).
/// `None` when facts are off or past their bounds (every site may run).
/// The compile's one activation pass (DECISIONS 225, `perry_wpfacts::
/// Activation`): dynamic reach reads its live `import()` sites, the facts
/// take it over (`run`). `None` with the facts off.
pub(crate) fn activation(
    modules: &perry_hir::ModuleMap,
    export_sources: perry_wpfacts::ExportSources,
    dynamic_code: bool,
    data_url_import: bool,
    dynamic_code_reach: &perry_hir::dynamic_code::DynamicCodeReach,
    roots: Vec<String>,
    node_addons: bool,
    native_externs: perry_wpfacts::NativeExterns,
    cache_dir: &Path,
) -> Option<perry_wpfacts::Activation> {
    if !perry_wpfacts::enabled_from_env() {
        return None;
    }
    let flags = format!("{dynamic_code} {data_url_import} {node_addons}");
    let memory = Memory::open(Stage::Activation, cache_dir, modules, &roots, &flags);
    let limit = facts_memory::limit();
    let memory_stop =
        MemoryStop::open(Stage::Activation, cache_dir, modules, &roots, &flags, limit);
    // It ran out in an earlier build: every dynamic edge stays, as with a
    // stopped pass, and `run` finds the same outcome.
    if memory.as_ref().is_some_and(Memory::ran_out)
        || memory_stop.as_ref().is_some_and(MemoryStop::ran_out)
    {
        return None;
    }
    let cfg = perry_wpfacts::FactsConfig {
        namespace_pairs: namespace_pairs_on(),
        roots,
        // The facts' negative controls act on this pass (it is theirs).
        no_int_ranges: matches!(
            std::env::var("PERRY_FACTS_INT_RANGES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_array_lengths: matches!(
            std::env::var("PERRY_FACTS_ARRAY_LENGTHS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_array_floor: matches!(
            std::env::var("PERRY_FACTS_ARRAY_FLOOR").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_array_reps: matches!(
            std::env::var("PERRY_FACTS_ARRAY_REPS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_const_arrays: matches!(
            std::env::var("PERRY_FACTS_CONST_ARRAYS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        // Off unless `=1` until VR-6.
        value_records: std::env::var("PERRY_FACTS_VALUE_RECORDS").as_deref() == Ok("1"),
        no_record_signatures: matches!(
            std::env::var("PERRY_FACTS_RECORD_SIGNATURES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_array_fields: matches!(
            std::env::var("PERRY_FACTS_ARRAY_FIELDS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_exact_rules: matches!(
            std::env::var("PERRY_FACTS_EXACT_RULES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_zero_sign: matches!(
            std::env::var("PERRY_FACTS_ZERO_SIGN").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_leaving_writes: matches!(
            std::env::var("PERRY_FACTS_LEAVING_WRITES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_version_relay: matches!(
            std::env::var("PERRY_FACTS_VERSION_RELAY").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_end_relay: matches!(
            std::env::var("PERRY_FACTS_END_RELAY").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_trip_bound: matches!(
            std::env::var("PERRY_FACTS_TRIP_BOUND").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_elem_undef: matches!(
            std::env::var("PERRY_FACTS_ELEM_UNDEF").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_const_numbers: matches!(
            std::env::var("PERRY_FACTS_CONST_NUMBERS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_guard_ranges: matches!(
            std::env::var("PERRY_FACTS_GUARD_RANGES").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        no_guard_presence: matches!(
            std::env::var("PERRY_FACTS_GUARD_PRESENCE").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        ),
        optimistic_json_key: std::env::var("PERRY_FACTS_OPTIMISTIC_JSON_KEY").as_deref() == Ok("1"),
        computed_proto_writes: perry_codegen::proto_guard_flag::allowed(),
        no_json_positions: false,
        node_addons,
        native_externs,
        sabotage: std::env::var("PERRY_FACTS_SABOTAGE")
            .ok()
            .filter(|s| !s.is_empty()),
        profile: std::env::var("PERRY_FACTS_PROFILE").is_ok_and(|v| v == "1"),
        budget_secs: env_count("PERRY_FACTS_BUDGET_SECS").filter(|&s| s != 0),
        max_work: Some(activation_budget()),
        stop: Some(facts_memory::flag()),
        max_pts: precise_bounds().1,
        export_sources,
        dynamic_code_reach: dynamic_code_reach.clone(),
        data_url_import,
        dynamic_code: dynamic_code.then(|| {
            "E14 the program can run interpreted code (deferred new Function/eval or node:vm)"
                .into()
        }),
        unit: false,
        jobs: perry_codegen::workers::unit_workers(),
        ..Default::default()
    };
    let inputs = facts_inputs(modules);
    let list: Vec<(String, &perry_hir::Module)> = inputs
        .iter()
        .map(|(p, m)| (p.clone(), m.as_ref()))
        .collect();
    let watch = facts_memory::Watch::start(std::time::Duration::ZERO);
    let activation = perry_wpfacts::activation(&list, &cfg);
    drop(watch);
    let stopped = activation.bound_error().is_some() && facts_memory::stopped();
    if let Some(memory_stop) = memory_stop.filter(|_| stopped) {
        memory_stop.remember();
    }
    if let Some(memory) = memory.filter(|_| {
        activation
            .bound_error()
            .is_some_and(|e| e.contains("max_work"))
    }) {
        memory.remember();
    }
    Some(activation)
}

fn facts_inputs(
    modules: &perry_hir::ModuleMap,
) -> Vec<(String, std::borrow::Cow<'_, perry_hir::Module>)> {
    modules
        .iter()
        .map(|(p, m)| {
            (
                p.display().to_string(),
                perry_codegen::codegen::entry_outline::logical_entry_module(m),
            )
        })
        .collect()
}

#[cfg(test)]
#[path = "program_facts/worker_roots_tests.rs"]
mod worker_roots_tests;

#[cfg(test)]
#[path = "program_facts/native_addon_tests.rs"]
mod native_addon_tests;

#[cfg(test)]
#[path = "program_facts/element_tests.rs"]
mod element_tests;

fn verification_sites(
    pf: &perry_wpfacts::ProgramFacts,
    path: Option<&str>,
) -> Vec<perry_codegen::verify_facts::SiteClaim> {
    use perry_codegen::verify_facts::{SiteClaim, SiteVerdict};
    pf.sites
        .iter()
        .enumerate()
        .filter_map(|(ordinal, site)| {
            if site.access.is_store() {
                return None;
            }
            let module = pf.module_paths.get(site.module as usize)?;
            if path.is_some_and(|path| path != module) {
                return None;
            }
            let verdict = match site.verdict {
                perry_wpfacts::Verdict::OwnLength => SiteVerdict::OwnLength,
                perry_wpfacts::Verdict::NativeMember => SiteVerdict::NativeMember,
                perry_wpfacts::Verdict::HostMember { .. }
                | perry_wpfacts::Verdict::HostGet { .. } => SiteVerdict::HostMember,
                perry_wpfacts::Verdict::T0Mono => SiteVerdict::T0Mono,
                perry_wpfacts::Verdict::T0Set => SiteVerdict::T0Set,
                perry_wpfacts::Verdict::E0 => SiteVerdict::E0,
                perry_wpfacts::Verdict::Dead => SiteVerdict::Dead,
                perry_wpfacts::Verdict::OwnDataOrAbsent => SiteVerdict::OwnDataOrAbsent,
                perry_wpfacts::Verdict::Throws => SiteVerdict::Throws,
                perry_wpfacts::Verdict::NsExport => SiteVerdict::NsExport,
                perry_wpfacts::Verdict::IntrinsicCall => SiteVerdict::IntrinsicCall,
                perry_wpfacts::Verdict::AccessorGet
                | perry_wpfacts::Verdict::AccessorSet
                | perry_wpfacts::Verdict::AddsKey
                | perry_wpfacts::Verdict::KnownObjectStore
                | perry_wpfacts::Verdict::HostSet { .. }
                | perry_wpfacts::Verdict::PerKind
                | perry_wpfacts::Verdict::ProxyTrap
                | perry_wpfacts::Verdict::No(_) => return None,
            };
            Some(SiteClaim {
                ordinal,
                module: module.clone(),
                byte_offset: site.byte_offset.checked_sub(1),
                key: site.key.clone(),
                is_call: site.is_call,
                bodies: site.bodies.clone(),
                verdict,
            })
        })
        .collect()
}

/// `PERRY_WP_ELEMENT_READS=0` withholds wpfacts' proven element reads
/// (`ModuleBindings::element_reads`): every element read keeps its guarded
/// tier (`internals/representation.md` §7, P4).
fn element_reads_enabled() -> bool {
    !matches!(
        std::env::var("PERRY_WP_ELEMENT_READS").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// The layout codegen lowers an admitted value record of template `tmpl`
/// with, when its literal is born in module `path` (VR-3a).
fn record_layout(
    pf: &perry_wpfacts::ProgramFacts,
    path: &str,
    tmpl: u32,
) -> Option<perry_codegen::FactsRecordLayout> {
    let t = match pf.templates.get(tmpl as usize) {
        Some(t) if t.id == tmpl => t,
        _ => pf.templates.iter().find(|t| t.id == tmpl)?,
    };
    let layout = t.record.as_ref().ok()?;
    let module = pf.module_paths.iter().position(|p| p == path)?;
    if t.module != Some(module as u32) {
        return None;
    }
    Some(perry_codegen::FactsRecordLayout {
        class_id: t.class_id,
        keys: layout.fields.iter().map(|(k, _)| k.clone()).collect(),
        numeric: layout
            .fields
            .iter()
            .map(|(_, r)| {
                matches!(
                    r,
                    perry_wpfacts::records::FieldRep::F64 | perry_wpfacts::records::FieldRep::I32
                )
            })
            .collect(),
        int32: layout
            .fields
            .iter()
            .map(|(_, r)| matches!(r, perry_wpfacts::records::FieldRep::I32))
            .collect(),
    })
}

/// wpfacts `Rep` as codegen's `FactsRep`, one to one.
fn facts_rep(r: perry_wpfacts::Rep) -> perry_codegen::FactsRep {
    use perry_codegen::{FactsArrRep, FactsElemRep, FactsRep};
    use perry_wpfacts::{ElemRep, Rep};
    match r {
        Rep::Boxed => FactsRep::Boxed,
        Rep::F64 => FactsRep::F64,
        Rep::I32 => FactsRep::I32,
        Rep::I64 => FactsRep::I64,
        Rep::Arr(a) => FactsRep::Arr(FactsArrRep {
            elem: match a.elem {
                ElemRep::Boxed => FactsElemRep::Boxed,
                ElemRep::F64 => FactsElemRep::F64,
                ElemRep::I32 => FactsElemRep::I32,
            },
            floor: a.floor,
            dense: a.dense,
            fixed: a.fixed,
            im: a.im,
            // Negative control `restrep` (I32 at rest B2): every int Array
            // is claimed at rest, so a rep-keyed load decodes a double word.
            at_rest: a.at_rest
                || (a.elem == ElemRep::I32
                    && std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("restrep")),
            // Negative control `noptr` (R-NOPTR-ELEM): every Array is claimed
            // to hold no pointer element, so the check mode witness fires on
            // an Array that holds an object.
            noptr: a.noptr || std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("noptr"),
        }),
        // A record's lanes reach codegen apart from this rep (`record_locals`,
        // `record_layouts`, the signatures' record slots); here it is Boxed.
        Rep::Record(_) => FactsRep::Boxed,
    }
}

#[cfg(test)]
#[path = "program_facts/method_call_tests.rs"]
mod method_call_tests;

#[cfg(test)]
#[path = "program_facts/accessor_kind_tests.rs"]
mod accessor_kind_tests;

#[cfg(test)]
#[path = "program_facts/budget_tests.rs"]
mod budget_tests;
