//! Driver: write `.ll` text to disk, shell out to `clang -c` to produce an
//! object file, and return its bytes.
//!
//! This is the seam that lets Perry's existing linking pipeline (nm scan +
//! `cc` invocation in `crates/perry/src/commands/compile.rs`) stay unchanged.
//! Both backends produce the same artifact — an object file as `Vec<u8>` —
//! so the rest of the compile pipeline doesn't care which one ran.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, anyhow, bail};

#[path = "linker_partial.rs"]
mod linker_partial;
#[path = "linker_temp.rs"]
mod linker_temp;
mod spooled_units;
#[cfg(not(target_os = "windows"))]
use linker_partial::unix_partial_linker;
use linker_temp::{
    FailedScratch, FailureRetention, PROCESS_FAILURE_RETENTION, TempPathGuard,
    reap_stale_llvm_scratch_once,
};
pub(crate) use spooled_units::compile_spooled_units_to_object;

/// The inlining perry runs before LLVM's own pipeline on a scan target, and
/// the cleanup after it. Two strings because perry's passes work between
/// them (`inprocess/stack_checks.rs`, `inprocess/inline_frames.rs`).
pub(crate) const EARLY_INLINE_PASS: &str = "always-inline";
pub(crate) const EARLY_CLEANUP_PASSES: &str = "function(mem2reg,sccp,dce)";

/// Cached result of the pre-flight clang probe — evaluated once per process.
/// `Some(default_triple)` if the probe succeeded, `None` if it failed.
static CLANG_PROBE: OnceLock<Option<String>> = OnceLock::new();

/// Strictly-monotonic per-process counter mixed into **output** temp paths
/// (`.o`, multi-unit partial-link staging, etc.) so two rayon codegen workers
/// can never clobber each other's objects. (Closes #509.)
///
/// The **input** `.ll` basename is deliberately **not** mixed with this
/// counter or wall-clock time: clang records the source path into the emitted
/// object (on ELF, into the object bytes themselves), so a pid/nanos/counter
/// in the `.ll` name made two identical compiles produce different objects on
/// Linux (#7131). The `.ll` is content-addressed instead; uniqueness of
/// concurrent same-content writes is handled by an atomic rename.
///
/// Which names actually reach the object, measured rather than assumed
/// (aarch64 Debian clang 19.1.7, ELF, no `-g`) — so nobody has to re-derive
/// this when reviewing a temp-path change:
///
/// | name                            | recorded in the `.o`?          |
/// |---------------------------------|--------------------------------|
/// | `.ll` **basename**              | YES — `STT_FILE` in `.symtab`  |
/// | `.ll` **directory**, process CWD| no (needs DWARF, i.e. `-g`)    |
/// | `-o` output path                | no                             |
/// | `ld -r` input / output paths    | no (`compile_units_to_object`) |
///
/// That is the whole reason only the `.ll` basename had to change: the counter
/// may stay in every *output* name, where it costs nothing and still closes
/// #509. And because the *directory* is recorded nowhere, #7144 could put every
/// compile's `.ll` in a directory of its own and delete it again.
///
/// **`PERRY_DEBUG_SYMBOLS` is not an exception**, contrary to what the comment
/// here used to say. `-g` was assumed to pull the `.ll`'s absolute path plus
/// `DW_AT_comp_dir` into DWARF, which would have made the file part of the
/// shipped object and forced it to persist at a stable path. Measured on a real
/// Perry module (Apple clang 21, `-target x86_64-unknown-linux-gnu` and
/// `aarch64-unknown-linux-gnu`): the `-g` object is **byte-identical** to the
/// one without it and carries **no `.debug_*` sections at all**. Perry's codegen
/// emits no `DICompileUnit`/`DIFile`/`!dbg` metadata, and `clang -g` on a `.ll`
/// lowers debug info that is in the IR rather than synthesising a compile unit
/// for the input file. So `-g` records nothing about where the `.ll` lived, and
/// the temp-file lifetime does not depend on it — see
/// `debug_symbols_do_not_change_what_the_object_records`. (Not measured on
/// COFF/Windows.)
static TEMP_NONCE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The environment inputs that decide what happens to the temp files.
///
/// Read once, in `compile_ll_to_object`, and threaded down rather than probed
/// where they are used: the lifecycle is then testable without a test mutating
/// process-wide environment underneath every other test in the binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TempFilePolicy {
    /// `PERRY_LLVM_KEEP_IR` — retain every intermediate and write the compile
    /// plan alongside it. The only input that changes the files' lifetime.
    keep: bool,
    /// `PERRY_DEBUG_SYMBOLS` — clang gets `-g`. Carried here only so the flag
    /// is a parameter rather than an env probe buried in plan construction; it
    /// deliberately does **not** affect cleanup (see `TEMP_NONCE_COUNTER`).
    debug_symbols: bool,
    /// `-O3` for this input, whatever the size-oriented default is.
    for_speed: bool,
    /// `-fsanitize=` for this input.
    sanitizer: Option<crate::native_mode::Sanitizer>,
}

impl TempFilePolicy {
    fn from_env() -> Self {
        Self {
            for_speed: false,
            sanitizer: None,
            keep: env::var_os("PERRY_LLVM_KEEP_IR").is_some(),
            debug_symbols: env::var_os("PERRY_DEBUG_SYMBOLS").is_some(),
        }
    }
}

/// FNV-1a 64-bit over `ll_text`. Stable across platforms and rustc versions
/// (unlike `DefaultHasher`), used only to content-address temp IR filenames so
/// clang embeds a deterministic source path (#7131). Collision risk is
/// acceptable for `/tmp` scratch files of compiler IR.
fn ll_content_hash(ll_text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in ll_text.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Content-addressed `.ll` path + per-process-unique `.o` path under `tmp_dir`.
///
/// The two names are asymmetric **on purpose**, and each half has already been
/// got wrong once:
///
/// * The `.ll` basename is a function of the IR bytes ALONE. clang records a
///   translation unit's source basename into the object, so anything else in
///   this name (pid, clock) lands in the shipped bytes — that was #7131.
/// * The `.o` basename must be unique per *process as well as* per call. The
///   output path is not recorded anywhere, so uniquifiers are free here, and
///   they are mandatory: `compile_ll_to_object` deletes the object once it has
///   read it, so two concurrent `perry` processes compiling identical IR that
///   agree on the name will delete it out from under each other. The counter
///   alone does not achieve this — it is per-process state, and every process
///   starts it at 0, so two processes with the same IR both pick
///   `..._0.o`. Measured before this was fixed: **8 of 12** concurrent
///   same-source compiles failed with "Failed to read clang output … No such
///   file or directory". This is #509 again, one scope out.
///
/// Both names additionally sit inside a `scratch_dir` that belongs to this call
/// alone (#7144). The directory name is *not* content-addressed — it must not
/// be, or two callers would share it again and the unlink would be racing a
/// sibling, which is the corner #7135 painted itself into. And it does not have
/// to be: only the basename reaches the object.
///
/// `pid` and `counter` are parameters rather than read in here so the property
/// above is testable without spawning processes.
fn llvm_temp_paths_for(tmp_dir: &Path, ll_text: &str, pid: u32, counter: u64) -> LlvmTempPaths {
    let hash = ll_content_hash(ll_text);
    let ll_name = format!("perry_llvm_{hash:016x}.ll");
    // The `.o` keeps its uniquifiers even inside a private directory. They cost
    // nothing, and the day someone flattens the layout again the object must
    // not silently go back to colliding across processes (#7140).
    let obj_name = format!("perry_llvm_{hash:016x}_{pid:x}_{counter:x}.o");
    let scratch = tmp_dir.join(format!("perry_llvm_scratch_{pid:x}_{counter:x}"));
    LlvmTempPaths {
        ll_path: scratch.join(&ll_name),
        obj_path: scratch.join(&obj_name),
        scratch_dir: scratch,
    }
}

/// Temp paths for one `compile_ll_to_object` call.
#[derive(Debug, Clone)]
struct LlvmTempPaths {
    /// Directory owned exclusively by this call, removed once the object bytes
    /// have been read.
    scratch_dir: PathBuf,
    ll_path: PathBuf,
    obj_path: PathBuf,
}

/// `llvm_temp_paths_for` with this process's pid and the next counter value.
/// Returns the paths plus `(pid, counter)` — the last two also name the
/// atomic-write staging file.
fn llvm_temp_paths(tmp_dir: &Path, ll_text: &str) -> (LlvmTempPaths, u32, u64) {
    let pid = std::process::id();
    let counter = TEMP_NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    (
        llvm_temp_paths_for(tmp_dir, ll_text, pid, counter),
        pid,
        counter,
    )
}

/// Staging name for the atomic `.ll` write. Must be unique per process for the
/// same reason the `.o` is: two processes holding identical IR reach this with
/// the same content hash and the same counter value.
fn ll_staging_path(ll_path: &Path, pid: u32, counter: u64) -> PathBuf {
    ll_path.with_extension(format!("ll.tmp.{pid:x}.{counter:x}"))
}

/// Write `ll_text` to a content-addressed path. Concurrent workers with the
/// same IR may race; we write via a unique `.tmp` then `rename` into place so
/// readers never see a partial file. A lost race (dest already exists) is fine
/// — the winner already wrote the same content.
fn write_ll_atomically(ll_path: &Path, ll_text: &str, pid: u32, counter: u64) -> Result<()> {
    // Fast path: already present (common under parallel multi-module compile
    // when two units share nothing but we re-hit the same hash only on true
    // content match — overwrite is still safe because the content is identical).
    if ll_path.is_file() {
        // Refresh contents in case a stale hash collision left wrong bytes
        // (vanishingly rare). Same-content rewrite is a no-op for readers that
        // already hold a descriptor open.
        if let Ok(existing) = fs::read(ll_path) {
            if existing == ll_text.as_bytes() {
                return Ok(());
            }
        }
    }
    let tmp = ll_staging_path(ll_path, pid, counter);
    {
        let mut f = fs::File::create(&tmp)
            .with_context(|| format!("Failed to create temp .ll file at {}", tmp.display()))?;
        f.write_all(ll_text.as_bytes())?;
    }
    match fs::rename(&tmp, ll_path) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Another worker won the rename, or dest exists. Prefer dest if it
            // already has the right bytes; otherwise fall back to a direct write.
            let _ = fs::remove_file(&tmp);
            if let Ok(existing) = fs::read(ll_path) {
                if existing == ll_text.as_bytes() {
                    return Ok(());
                }
            }
            fs::write(ll_path, ll_text.as_bytes())
                .with_context(|| format!("Failed to write temp .ll file at {}", ll_path.display()))
        }
    }
}

#[derive(Debug, Clone)]
struct ClangCompilePlan {
    clang: PathBuf,
    effective_target: String,
    clang_args: Vec<String>,
    analysis_clang_args: Vec<String>,
    native_tuning_arg: Option<String>,
    ll_path: PathBuf,
    obj_path: PathBuf,
    stderr_remarks_path: PathBuf,
    /// Set when the stack map is being compacted: clang emits assembly here
    /// instead of an object, the stack-map block is rewritten (see
    /// `crate::gc_map`), and the result is assembled to `obj_path`.
    asm_path: Option<PathBuf>,
}

/// The CPU every object for `effective_target` is compiled for when nothing
/// asks otherwise: a fixed baseline per target triple, never the build
/// machine. A program compiled on an AVX-512 box and on an AVX2 laptop is the
/// same program.
///
///   - x86-64 desktop and server targets (Linux, macOS, Windows): `x86-64-v3`
///     (AVX2, BMI1/2, FMA, MOVBE: Haswell / Zen 1 and later). The runtime and
///     stdlib archives are built at the same level (`.cargo/config.toml`).
///     Android, HarmonyOS and the iOS simulator on x86-64 keep the LLVM
///     baseline.
///   - Apple aarch64 macOS: `apple-m1`. Codegen decides whether to emit
///     `llvm.aarch64.fjcvtzs` (FEAT_JSCVT) from the TRIPLE alone, because
///     clang's default CPU for `arm64-apple-macos*` is `apple-m1`; see
///     `inprocess::default_cpu_for_triple`, the other half of that pair.
///     Naming the baseline makes what we emit and what we target the same
///     decision (a virtualised macOS CI runner once detected a CPU without
///     the feature and every compile died in instruction selection).
///   - Everything else (aarch64 Linux/Android = armv8-a, iOS, riscv, wasm):
///     no flag, the target's LLVM baseline.
fn baseline_cpu_for_target(effective_target: &str) -> Option<&'static str> {
    let os = crate::codegen::target_os_of(effective_target);
    let is_aarch64 =
        effective_target.starts_with("arm64") || effective_target.starts_with("aarch64");
    if effective_target.starts_with("x86_64") && matches!(os, Some("linux" | "macos" | "windows")) {
        Some("x86-64-v3")
    } else if is_aarch64 && os == Some("macos") {
        Some("apple-m1")
    } else {
        None
    }
}

/// Resolve the CPU flag for one `.ll` → `.o` compile (#6125).
///
/// `requested` is the value of `PERRY_TARGET_CPU`, set directly or promoted
/// by the compile driver from `--march` / perry.toml `[build] march` /
/// `[build] native_tuning`:
///
///   - `None` (unset): the target triple's fixed baseline,
///     `baseline_cpu_for_target`. Host and explicit-triple builds of the same
///     triple get the same flag; the build machine's CPU never enters.
///   - `"native"`: explicit opt-in to the build machine's full instruction
///     set. The result only runs on CPUs with every extension the build box
///     has (an AVX-512 build box gives a binary that SIGILLs without AVX-512).
///   - `"generic"` / `"off"` / `"none"` / `"0"` / `"false"`: no flag, the
///     target architecture's LLVM baseline (x86-64 v1 on x86-64).
///   - anything else: an explicit LLVM CPU name (`x86-64-v2`, `x86-64-v4`,
///     `znver2`, `apple-m1`, …) the emitted code must not exceed.
///
/// The flag spelling follows the EFFECTIVE target, not the host: x86 targets
/// take `-march=<cpu>`, everything else (aarch64/arm, riscv) `-mcpu=<cpu>`.
fn cpu_tuning_arg_for(requested: Option<&str>, effective_target: &str) -> Option<String> {
    let arch_flag = |cpu: &str| {
        let is_x86 = effective_target.starts_with("x86_64")
            || effective_target.starts_with("i686")
            || effective_target.starts_with("i586");
        if is_x86 {
            format!("-march={cpu}")
        } else {
            format!("-mcpu={cpu}")
        }
    };
    match requested.map(str::trim).filter(|s| !s.is_empty()) {
        None => baseline_cpu_for_target(effective_target).map(arch_flag),
        Some("generic") | Some("off") | Some("none") | Some("0") | Some("false") => None,
        Some(cpu) => Some(arch_flag(cpu)),
    }
}

/// Size optimization is **on by default**, for the code it costs nothing:
/// functions without a loop. #8418 measured 346.7 MiB off a 4,743-module
/// executable for `-Os`, and six small benchmarks within 0.8% of `-O3`.
/// Programs that spend their time in larger loops do lose speed to it, so on
/// native targets `inprocess::loop_speed` takes the size attribute off every
/// function that holds a loop before the optimizer runs.
///
/// `PERRY_LL_SIZE_OPT=0` (or `off`/`false`/`no`) restores `-O3` for bisection or
/// for a build that would rather have the compile time back.
fn size_optimization_requested(value: Option<&str>) -> bool {
    match value.map(str::trim).map(str::to_ascii_lowercase) {
        None => true,
        Some(value) => !matches!(value.as_str(), "0" | "false" | "off" | "no"),
    }
}

/// Select the LLVM optimization level for generated application modules.
///
/// Normal builds retain Perry's measured `-Os` default (or the existing
/// `PERRY_LL_SIZE_OPT=0` opt-out to `-O3`). `PERRY_LL_OPT_LEVEL` is an explicit
/// diagnostic/build-through override for dependency bundles whose generated
/// functions are too large for a useful optimized build. It accepts the same
/// level spellings as clang and deliberately leaves an unrecognized value on
/// the normal default instead of silently disabling optimization.
fn application_opt_flag(explicit: Option<&str>, size_opt: Option<&str>) -> &'static str {
    match explicit
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("0" | "o0") => "-O0",
        Some("1" | "o1") => "-O1",
        Some("2" | "o2") => "-O2",
        Some("3" | "o3") => "-O3",
        Some("s" | "os") => "-Os",
        Some("z" | "oz") => "-Oz",
        _ if size_optimization_requested(size_opt) => "-Os",
        _ => "-O3",
    }
}

fn application_opt_flag_from_env() -> &'static str {
    application_opt_flag(
        env::var("PERRY_LL_OPT_LEVEL").ok().as_deref(),
        env::var("PERRY_LL_SIZE_OPT").ok().as_deref(),
    )
}

/// Whether this build makes code whose only purpose is run-time speed. A debug
/// build (`-O0`) does not: a source function is lowered to one body, that body
/// is called where it is called, and the text passes that only save
/// instructions stay out. Asked where such code is decided, never where it is
/// used, so every consumer sees a function without a specialization, which is
/// what most functions are in every build. Code a call or the runtime needs is
/// not decided here. The level keys the object and build caches
/// (`PERRY_LL_OPT_LEVEL`).
pub(crate) fn builds_for_speed() -> bool {
    application_opt_flag_from_env() != "-O0"
}

fn size_function_attrs_for_opt_flag(flag: &str) -> &'static str {
    match flag {
        "-Os" => " optsize",
        "-Oz" => " optsize minsize",
        _ => "",
    }
}

/// LLVM's size-oriented pass pipeline does not add frontend function
/// attributes. In particular, AArch64 machine outlining consults `minsize`,
/// so selecting default<Oz> alone still emits speed-oriented machine code.
/// Share the driver's exact option resolution with both IR renderers.
pub(crate) fn application_size_function_attrs() -> &'static str {
    size_function_attrs_for_opt_flag(application_opt_flag_from_env())
}

impl ClangCompilePlan {
    /// Clang runs the passes of a sanitizer when it is told `-fsanitize=`, and
    /// the backend inside the compiler when it reads the same argument.
    fn watch_with(&mut self, sanitizer: crate::native_mode::Sanitizer) {
        for args in [&mut self.clang_args, &mut self.analysis_clang_args] {
            args.push(sanitizer.clang_flag());
        }
    }

    fn optimize_for_speed(&mut self) {
        for args in [&mut self.clang_args, &mut self.analysis_clang_args] {
            for arg in args.iter_mut().filter(|arg| arg.starts_with("-O")) {
                *arg = "-O3".to_string();
            }
        }
    }
}

/// Code compiled for a scan target is found by the collector's scan of the machine
/// stack, which names an object only by a word inside `[header, end]` of it.
/// The LLVM passes whose job is to replace an address base by another value
/// are therefore off for every function perry emits: loop strength reduction
/// (it steps a pointer `a - 8k` for `a[i - k]`, and keeps `q - p` beside `p`
/// in place of `q`), and on aarch64 the backend's GEP split (it hoists
/// `base + c * 8` with a negative `c`). Both are codegen-pipeline options of
/// the process (`inprocess::global_init`), and clang arguments on the external
/// path. Not a proof that no other pass makes such a value: the pipeline test
/// below pins the pass list so that a new LLVM cannot add one unseen.
///
/// `keep` is true for a shadow target (its roots are precise), and under
/// `PERRY_KEEP_LSR=1`, the test word of the pipeline assertion below.
pub(crate) fn base_rewrite_off_options(keep: bool, aarch64: bool) -> Vec<&'static str> {
    let mut options = Vec::new();
    if !keep {
        options.push("-disable-lsr");
        if aarch64 {
            options.push("-aarch64-enable-gep-opt=false");
        }
    }
    options
}

pub(crate) fn keeps_base_rewrites(effective_target: &str) -> bool {
    !crate::codegen::helpers::scan_target(effective_target)
        || std::env::var_os("PERRY_KEEP_LSR").is_some()
}

pub(crate) fn targets_aarch64(effective_target: &str) -> bool {
    effective_target.starts_with("aarch64") || effective_target.starts_with("arm64")
}

fn build_clang_compile_plan(
    clang: PathBuf,
    ll_path: PathBuf,
    obj_path: PathBuf,
    target_triple: Option<&str>,
    debug_symbols: bool,
    compact_gc_map: bool,
) -> ClangCompilePlan {
    let effective_target = target_triple
        .map(|s| s.to_string())
        .unwrap_or_else(crate::codegen::default_target_triple);
    let requested_cpu = std::env::var("PERRY_TARGET_CPU").ok();
    let native_tuning_arg = cpu_tuning_arg_for(requested_cpu.as_deref(), &effective_target);
    let stderr_remarks_path = PathBuf::from(format!("{}.clang-stderr", obj_path.display()));

    // Perry defaults to SIZE-optimized native output: `-Os` measured no runtime
    // cost on the benchmark corpus (see `size_optimization_requested`), and it
    // materially shrinks dense generated bundles. `PERRY_LL_SIZE_OPT=0` restores
    // `-O3`; the explicit `PERRY_LL_OPT_LEVEL` override wins over both. There is
    // no implicit module-size-driven policy change.
    let opt_flag = application_opt_flag_from_env();

    // Compacting the stack map means going through assembly, because that is
    // where LLVM prints the map's function addresses as symbol *names* — the
    // one form that needs neither relocation parsing nor a second link. Only
    // the statepoint backends emit a stack map, so only they pay for it, and
    // the cost is small: `-S` takes the same time as `-c` (codegen is the
    // cost, printing text is free) and assembling is ~0.02s per module.
    let asm_path = compact_gc_map.then(|| PathBuf::from(format!("{}.s", obj_path.display())));

    let mut clang_args = vec![
        if compact_gc_map { "-S" } else { "-c" }.to_string(),
        opt_flag.to_string(),
    ];
    // A parameter rather than an env probe so a test can pin what `-g` does
    // and does not reach — measured in #7144: on a Perry `.ll` it produces a
    // byte-identical object with no `.debug_*` sections, because Perry's
    // codegen emits no DI metadata for clang to lower. See `TEMP_NONCE_COUNTER`.
    if debug_symbols {
        clang_args.push("-g".to_string());
    }
    clang_args.push("-fno-math-errno".to_string());
    for option in base_rewrite_off_options(
        keeps_base_rewrites(&effective_target),
        targets_aarch64(&effective_target),
    ) {
        clang_args.extend(["-mllvm".to_string(), option.to_string()]);
    }
    // Inline-hot-small (#6850 follow-up): raise LLVM's `-inlinehint-threshold`
    // so `inlinehint`-marked callees (Perry stamps that ONLY on small functions
    // with an in-loop call site — see codegen/function.rs) actually inline into
    // their hot loops. The default hint threshold (325) is below the ~800 cost
    // of a NaN-boxed bit-mixer kernel. This only lifts the ceiling for hinted
    // functions; every other function keeps the base -O3 threshold, so cold
    // code is untouched (the anti-bloat property). Only meaningful at -O3.
    if opt_flag == "-O3" && crate::codegen::helpers::inline_hot_small_enabled() {
        clang_args.push("-mllvm".to_string());
        clang_args.push(format!(
            "-inlinehint-threshold={}",
            crate::codegen::helpers::inline_hot_small_hint_threshold()
        ));
    }
    if let Some(arg) = &native_tuning_arg {
        clang_args.push(arg.clone());
    }
    clang_args.push(ll_path.display().to_string());
    clang_args.push("-o".to_string());
    clang_args.push(asm_path.as_ref().unwrap_or(&obj_path).display().to_string());
    clang_args.push("-target".to_string());
    clang_args.push(effective_target.clone());

    let mut analysis_clang_args = vec![opt_flag.to_string(), "-fno-math-errno".to_string()];
    if crate::fallback_diag::enabled() {
        // LLVM22's statepoint machine-call lowering does not retain nomerge.
        // A backend tail merge erases the distinct call-site discriminators.
        // This diagnostic-only choice is subject to the instruction gate.
        for args in [&mut clang_args, &mut analysis_clang_args] {
            args.extend(["-mllvm".into(), "-enable-tail-merge=false".into()]);
        }
    }
    if effective_target.starts_with("wasm32") {
        for args in [&mut clang_args, &mut analysis_clang_args] {
            args.extend(
                [
                    "-mexception-handling",
                    "-mllvm",
                    "-wasm-enable-eh",
                    "-mllvm",
                    "-wasm-use-legacy-eh=false",
                ]
                .into_iter()
                .map(str::to_string),
            );
        }
    }
    if let Some(arg) = &native_tuning_arg {
        analysis_clang_args.push(arg.clone());
    }
    analysis_clang_args.push("-target".to_string());
    analysis_clang_args.push(effective_target.clone());

    ClangCompilePlan {
        clang,
        effective_target,
        clang_args,
        analysis_clang_args,
        native_tuning_arg,
        ll_path,
        obj_path,
        stderr_remarks_path,
        asm_path,
    }
}

/// The target machine's datalayout with the GC address space declared
/// non-integral (`ni:1`): a `ptr addrspace(1)` is a GC reference whose bits
/// may change at any safepoint, so no pass may invent an integer round trip
/// through it. Targets whose layout already lists non-integral spaces (wasm:
/// `ni:1:10:20`) keep theirs, with 1 added if missing.
pub(crate) fn gc_data_layout(layout: &str) -> String {
    let mut parts: Vec<String> = layout.split('-').map(str::to_string).collect();
    match parts.iter_mut().find(|p| p.starts_with("ni:")) {
        Some(ni) if ni[3..].split(':').any(|space| space == "1") => {}
        Some(ni) => ni.push_str(":1"),
        None => parts.push("ni:1".to_string()),
    }
    parts.join("-")
}

/// The LLVM `opt` the statepoint rewrite runs: `PERRY_LLVM_OPT`, then
/// Homebrew LLVM, then PATH.
fn find_opt() -> Option<PathBuf> {
    std::env::var("PERRY_LLVM_OPT")
        .map(PathBuf::from)
        .ok()
        .filter(|p| p.exists())
        .or_else(|| {
            [
                "/opt/homebrew/opt/llvm/bin/opt",
                "/usr/local/opt/llvm/bin/opt",
            ]
            .iter()
            .map(PathBuf::from)
            .find(|p| p.exists())
        })
        .or_else(|| which_in_path("opt"))
}

/// Whether a module can reach the external `opt` and `clang` backend.
pub fn host_clang_emits_objects() -> bool {
    !inprocess_requested(false)
}

/// The external tools object emission runs, for the object-cache key: each
/// tool's resolved path, size, mtime and `--version` text (two snapshot
/// builds of one LLVM can share a path and a version string). PATH and the `PERRY_LLVM_*`
/// overrides reach an object only through these, so another `opt` or `clang`
/// changes the key and an unrelated PATH entry does not. The bundled LLVM runs
/// neither tool, so a compile that uses it names none. Resolved once per
/// process.
pub fn object_toolchain_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(|| {
        if !host_clang_emits_objects() {
            return "bundled".to_string();
        }
        [("opt", find_opt()), ("clang", find_clang())]
            .into_iter()
            .map(|(name, tool)| match tool {
                Some(tool) => {
                    let tool = fs::canonicalize(&tool).unwrap_or(tool);
                    let version = Command::new(&tool)
                        .arg("--version")
                        .output()
                        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
                        .unwrap_or_default();
                    let (len, mtime) = fs::metadata(&tool)
                        .map(|meta| {
                            let mtime = meta
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map_or(0, |d| d.as_nanos());
                            (meta.len(), mtime)
                        })
                        .unwrap_or((0, 0));
                    format!("{name}={}:{len}:{mtime}:{version}", tool.display())
                }
                None => format!("{name}=none"),
            })
            .collect::<Vec<_>>()
            .join("|")
    })
}

fn which_in_path(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(name))
            .find(|p| p.exists())
    })
}

pub fn compile_ll_to_object(ll_text: &str, target_triple: Option<&str>) -> Result<Vec<u8>> {
    let native_roots = crate::codegen::helpers::scan_roots();
    compile_ll_to_object_with_native_roots(ll_text, target_triple, native_roots)
}

/// Owned text path: LLVM releases the input immediately after parsing it.
pub(crate) fn compile_owned_ll_to_object(
    ll_text: String,
    target_triple: Option<&str>,
) -> Result<Vec<u8>> {
    let native_roots = crate::codegen::helpers::scan_roots();
    compile_owned_ll_with_native_roots(ll_text, target_triple, native_roots)
}

fn compile_owned_ll_with_native_roots(
    mut ll_text: String,
    target_triple: Option<&str>,
    native_roots: bool,
) -> Result<Vec<u8>> {
    let tmp_dir = env::temp_dir();
    reap_stale_llvm_scratch_once(&tmp_dir);
    if let Some(debug) = crate::debug_info::attach_line_tables(&ll_text) {
        ll_text = debug;
    }
    compile_input_to_object_in_with_retention(
        &tmp_dir,
        std::borrow::Cow::Owned(ll_text),
        target_triple,
        TempFilePolicy::from_env(),
        native_roots,
        &PROCESS_FAILURE_RETENTION,
    )
}

fn compile_ll_to_object_with_native_roots(
    ll_text: &str,
    target_triple: Option<&str>,
    native_roots: bool,
) -> Result<Vec<u8>> {
    let tmp_dir = env::temp_dir();
    reap_stale_llvm_scratch_once(&tmp_dir);
    // #9856: turn codegen's `; perrydbg` line markers into DWARF line-table
    // metadata. Only markers present means `--debug-symbols` emitted them.
    let debug_ll = crate::debug_info::attach_line_tables(ll_text);
    let ll_text: &str = debug_ll.as_deref().unwrap_or(ll_text);
    compile_ll_to_object_in_with_retention(
        &tmp_dir,
        ll_text,
        target_triple,
        TempFilePolicy::from_env(),
        native_roots,
        &PROCESS_FAILURE_RETENTION,
    )
}

/// The target a compile without an explicit one is for.
pub fn host_triple() -> String {
    crate::codegen::default_target_triple()
}

/// The object of a native file: optimized for speed, with no garbage-collector
/// step. `PERRY_LL_OPT_LEVEL` still wins. With a sanitizer, its passes run on
/// the functions whose attribute asks for them.
pub fn compile_native_mode_object(
    ll_text: String,
    target_triple: Option<&str>,
    sanitizer: Option<crate::native_mode::Sanitizer>,
) -> Result<Vec<u8>> {
    let tmp_dir = env::temp_dir();
    reap_stale_llvm_scratch_once(&tmp_dir);
    compile_input_to_object_in_with_retention(
        &tmp_dir,
        std::borrow::Cow::Owned(ll_text),
        target_triple,
        TempFilePolicy {
            for_speed: env::var_os("PERRY_LL_OPT_LEVEL").is_none(),
            sanitizer,
            ..TempFilePolicy::from_env()
        },
        false,
        &PROCESS_FAILURE_RETENTION,
    )
}

/// Whether the processor that native files are compiled for has the CRC-32C
/// instruction: the one `--march` names, else the baseline of the target.
#[cfg(feature = "llvm-inprocess")]
pub fn has_crc32c(target_triple: Option<&str>) -> Result<bool> {
    let (effective_target, args) = native_plan_args(target_triple, false);
    crate::inprocess::has_crc32c(&effective_target, &args)
}

#[cfg(not(feature = "llvm-inprocess"))]
pub fn has_crc32c(_target_triple: Option<&str>) -> Result<bool> {
    Ok(false)
}

#[cfg(all(test, feature = "llvm-inprocess"))]
pub(crate) fn cpu_has_crc32c(triple: &str, cpu: &str) -> Result<bool> {
    let args = match cpu {
        "" => vec![],
        cpu => vec![format!("-mcpu={cpu}")],
    };
    crate::inprocess::has_crc32c(triple, &args)
}

/// `compile_ll_to_object` with the temp root and the file-lifetime policy as
/// arguments instead of process state.
///
/// Both are parameters so the temp-file *lifecycle* — the subject of #7144 — is
/// testable: a test can hand this an empty directory of its own and assert what
/// is left in it, without racing every other test in the binary over `TMPDIR`
/// or `PERRY_LLVM_KEEP_IR`.
///
/// Cleanup policy, in one place:
///
/// * **success**: the object is read into memory, and the per-call directory
///   goes with it — a compile leaves nothing behind (#7144).
/// * **failure** (clang non-zero, or the object cannot be read): the first
///   failure's IR is retained for diagnosis; later failures are removed (#8249).
/// * **`PERRY_LLVM_KEEP_IR`**: everything is kept and its location printed,
///   plus the compile plan as JSON.
/// * **`PERRY_DEBUG_SYMBOLS`**: no effect on any of the above. It was believed
///   to put the `.ll`'s absolute path into DWARF; measured, it does not put
///   anything there at all. See `TEMP_NONCE_COUNTER`.
/// exp/llvm-inprocess Phase 2: plan argv for a natively-constructed module,
/// produced by the SAME decision code as the clang path so optimization and
/// CPU tuning cannot drift. The paths in the argv are placeholders the
/// in-process interpreter skips.
#[cfg(feature = "llvm-inprocess")]
pub(crate) fn native_plan_args(
    target_triple: Option<&str>,
    native_roots: bool,
) -> (String, Vec<String>) {
    let plan = build_clang_compile_plan(
        PathBuf::from("(in-process)"),
        PathBuf::from("(native-module)"),
        PathBuf::from("(native-object)"),
        target_triple,
        env::var_os("PERRY_DEBUG_SYMBOLS").is_some(),
        native_roots,
    );
    (plan.effective_target, plan.clang_args)
}

/// Finish an in-process emission whose plan asked for `-S`.
///
/// **#7982.** The statepoint backends compact the stack map at ASSEMBLY time
/// (#7314) — that is where LLVM prints the map's function addresses as symbol
/// names — so `build_clang_compile_plan` puts `-S` in the argv and what comes
/// back from `optimize_and_emit_module` is assembler TEXT, not an object. The
/// textual in-process path has always run the rewrite-and-assemble step; the
/// **native** construction path returned the bytes straight to the object
/// cache, which wrote assembly into a `.o` and killed the link with
/// `ld: unknown file type`.
///
/// That defect was invisible for as long as native construction could not
/// build `ptr addrspace(1)` at all: the run died earlier, in the reader. Fixing
/// the reader is what exposed it, which is the usual shape — a gate that fails
/// early hides everything behind it.
///
/// A plan without `-S` (the non-statepoint backends) passes its bytes through
/// untouched.
#[cfg(feature = "llvm-inprocess")]
pub(crate) fn finish_native_emission(
    bytes: Vec<u8>,
    effective_target: &str,
    clang_args: &[String],
) -> Result<Vec<u8>> {
    if !clang_args.iter().any(|a| a == "-S") {
        return Ok(bytes);
    }
    // A debug build's unit is already an object with its compact map
    // (`inprocess::direct_object`).
    if crate::inprocess::is_object(&bytes) {
        return Ok(bytes);
    }
    let pid = std::process::id();
    let counter = TEMP_NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let scratch = std::env::temp_dir().join(format!("perry_native_asm_{pid:x}_{counter:x}"));
    let _cleanup = TempPathGuard::with(&scratch, false);
    fs::create_dir_all(&scratch)
        .with_context(|| format!("Failed to create {}", scratch.display()))?;
    let asm_path = scratch.join("module.s");
    let obj_path = scratch.join("module.o");
    fs::write(&asm_path, &bytes)
        .with_context(|| format!("Failed to write {}", asm_path.display()))?;
    let assembled = crate::gc_map::compact_and_assemble(
        None,
        effective_target,
        &asm_path,
        &obj_path,
        clang_args,
    )
    .and_then(|()| {
        fs::read(&obj_path)
            .with_context(|| format!("Failed to read assembled {}", obj_path.display()))
    });
    let _ = fs::remove_dir_all(&scratch);
    assembled
}

/// [`finish_native_emission`] for every piece the in-process backend emitted,
/// then one linker input: the piece itself when there is one, otherwise the
/// pieces combined exactly as codegen units are (#10586 — the fast-emit
/// budget's offenders are emitted apart from their siblings).
pub(crate) fn finish_native_pieces(
    pieces: Vec<Vec<u8>>,
    effective_target: &str,
    clang_args: &[String],
) -> Result<Vec<u8>> {
    let mut objs = pieces
        .into_iter()
        .map(|piece| {
            finish_native_emission(piece, effective_target, clang_args)
                .map(|obj| finish_object(obj, effective_target))
        })
        .collect::<Result<Vec<_>>>()?;
    match objs.len() {
        0 => Err(anyhow!("the in-process backend emitted no object")),
        1 => Ok(objs.pop().expect("one piece")),
        _ => merge_unit_objects(&objs),
    }
}

/// Route `.ll -> .o` through the LLVM C API inside this process (no clang
/// subprocess, no `.ll` on disk).
///
/// **ON BY DEFAULT.** Perry links LLVM 23 statically and ships self-contained,
/// so there is no "find a compatible clang" step to get wrong. It is also
/// load-bearing rather than a preference: the explicit statepoint bridge is
/// gone (#7348), leaving RS4GC as the only native-root backend, and RS4GC
/// cannot round-trip its IR through an external `opt` + a different clang
/// (#7339).
///
/// `PERRY_LLVM_INPROCESS=0`/`off`/`false` selects the clang subprocess on
/// platforms without native statepoints. Large codegen-unit-split modules default to direct C-API native
/// construction because materializing their textual IR is itself a dominant
/// serial cost; `=1` selects the legacy in-process text transport, while
/// `=diff` builds both arms and compares them. Small modules retain the mature
/// text transport unless `=native` is explicit.
///
/// The value participates in both the build cache and the object cache keys,
/// so the backends can never share a cached object.
pub(crate) fn inprocess_requested(native_roots: bool) -> bool {
    // Native rooting requires the same LLVM pipeline that publishes frame homes.
    // Transport preferences cannot bypass the linear statepoint lowering.
    if native_roots {
        return true;
    }
    match env::var("PERRY_LLVM_INPROCESS").as_deref() {
        Ok("0") | Ok("off") | Ok("false") => false,
        // Explicitly asked for: honour it even without the feature, so the
        // stub below can say "rebuild with the feature" instead of silently
        // serving the text path to an A/B arm that asked for this backend.
        Ok(_) => true,
        // Unset means ON *iff* the backend is actually compiled in. It is a
        // default feature, so that is the normal case — but a
        // `--no-default-features` build must keep working, and defaulting to
        // `true` there would route every compile into the not-built-in stub
        // and fail the build outright.
        Err(_) => cfg!(feature = "llvm-inprocess"),
    }
}

#[cfg(feature = "llvm-inprocess")]
fn compile_ll_inprocess_in(
    tmp_dir: &Path,
    ll_text: std::borrow::Cow<'_, str>,
    target_triple: Option<&str>,
    policy: TempFilePolicy,
    native_roots: bool,
    failure_retention: &FailureRetention,
) -> Result<Vec<u8>> {
    let (paths, _pid, _nonce) = llvm_temp_paths(tmp_dir, &ll_text);
    let _cleanup = TempPathGuard::with(&paths.scratch_dir, policy.keep);
    let failed_scratch = FailedScratch::new(
        &paths.scratch_dir,
        &paths.ll_path,
        policy.keep,
        failure_retention,
    );
    // Use the same optimization, CPU-tuning, and inline-hint plan as the clang
    // path so the backends cannot drift independently.
    let mut plan = build_clang_compile_plan(
        PathBuf::from("(in-process)"),
        paths.ll_path.clone(),
        paths.obj_path.clone(),
        target_triple,
        policy.debug_symbols,
        native_roots,
    );
    if policy.for_speed {
        plan.optimize_for_speed();
    }
    if let Some(sanitizer) = policy.sanitizer {
        plan.watch_with(sanitizer);
    }
    // #7131 parity: the module identifier is the content-addressed basename,
    // the only name that can reach the object bytes.
    let module_name = paths
        .ll_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "perry_module.ll".to_string());
    if policy.keep {
        fs::create_dir_all(&paths.scratch_dir)
            .with_context(|| format!("Failed to create {}", paths.scratch_dir.display()))?;
        fs::write(&paths.ll_path, ll_text.as_bytes())
            .with_context(|| format!("Failed to write {}", paths.ll_path.display()))?;
        let metadata_path = PathBuf::from(format!("{}.compile-plan.json", plan.obj_path.display()));
        write_compile_plan_metadata(&plan, &metadata_path)?;
        eprintln!("[perry-codegen] kept LLVM IR: {}", paths.ll_path.display());
        eprintln!(
            "[perry-codegen] kept compile metadata: {}",
            metadata_path.display()
        );
    }
    let stored = crate::unit_cache::current().map(|store| {
        // The plan's paths belong to this call; what the backend reads of them
        // is the module name, a hash of the text.
        let paths = [
            Some(&plan.ll_path),
            Some(&plan.obj_path),
            plan.asm_path.as_ref(),
        ]
        .map(|path| path.map(|path| path.display().to_string()));
        let args = plan
            .clang_args
            .iter()
            .filter(|arg| !paths.iter().flatten().any(|path| path == *arg))
            .map(String::as_str);
        let mut key = store.key(&plan.effective_target, args, native_roots);
        key.field(b"text");
        key.field(ll_text.as_bytes());
        store.entry(key)
    });
    if let Some(object) = stored.as_ref().and_then(|entry| entry.reuse()) {
        if env::var_os("PERRY_CODEGEN_UNIT_TIMINGS").is_some() {
            eprintln!("[perry] codegen: {module_name}: reused object for LLVM unit 1/1");
        }
        return Ok(object);
    }
    // Preserve the existing first-failure IR diagnostic on disk for owned
    // input. Successful parses can then free the source before optimization.
    let borrowed_ir = match &ll_text {
        std::borrow::Cow::Borrowed(text) => Some(*text),
        std::borrow::Cow::Owned(_) => {
            if !policy.keep {
                fs::create_dir_all(&paths.scratch_dir)?;
                fs::write(&paths.ll_path, ll_text.as_bytes())?;
            }
            None
        }
    };
    let retain_failure = |error| match borrowed_ir {
        Some(text) => failed_scratch.finish_with_ir(error, text),
        None => failed_scratch.finish(error),
    };
    let object = match crate::inprocess::compile_ll_to_object_inprocess(
        ll_text,
        &plan.effective_target,
        &plan.clang_args,
        &module_name,
        native_roots,
    ) {
        // A unit whose fast-emit offenders were emitted apart (#10586): each
        // piece is finished on its own and the pieces are merged.
        Ok(pieces) if pieces.len() > 1 => {
            let obj = finish_native_pieces(pieces, &plan.effective_target, &plan.clang_args)
                .map_err(|error| retain_failure(error))?;
            if policy.keep {
                let _ = fs::create_dir_all(&paths.scratch_dir);
                if let Err(e) = fs::write(&plan.obj_path, &obj) {
                    eprintln!(
                        "[perry-codegen] could not keep {}: {e}",
                        plan.obj_path.display()
                    );
                } else {
                    eprintln!("[perry-codegen] kept object: {}", plan.obj_path.display());
                }
            } else {
                let _ = fs::remove_dir_all(&paths.scratch_dir);
            }
            Ok(obj)
        }
        // Statepoint plans ask for `-S`: #7314's compact-map rewriter operates
        // on assembly. Rewrite and assemble those bytes before returning them.
        // Not a debug build's unit: that one is an object with its map already
        // (`inprocess::direct_object`) and takes the arm below.
        Ok(mut pieces)
            if plan.asm_path.is_some()
                && !pieces
                    .last()
                    .is_some_and(|piece| crate::inprocess::is_object(piece)) =>
        {
            let bytes = pieces.pop().expect("one piece");
            let asm_path = plan.asm_path.as_ref().expect("checked");
            if let Some(parent) = asm_path.parent() {
                fs::create_dir_all(parent).ok();
            }
            fs::write(asm_path, &bytes)
                .with_context(|| format!("Failed to write {}", asm_path.display()))
                .map_err(|error| retain_failure(error))?;
            crate::gc_map::compact_and_assemble(
                None,
                &plan.effective_target,
                asm_path,
                &plan.obj_path,
                &plan.clang_args,
            )
            .map_err(|error| retain_failure(error))?;
            let obj = fs::read(&plan.obj_path)
                .with_context(|| format!("Failed to read assembled {}", plan.obj_path.display()))
                .map_err(|error| retain_failure(error))?;
            if policy.keep {
                // This arm retains the object too — `compact_and_assemble`
                // wrote it to `plan.obj_path` and the scratch dir survives
                // below — but it never said so. `PERRY_LLVM_KEEP_IR`'s contract
                // is that the location is PRINTED, and every consumer that
                // parses `kept object:` went blind the moment statepoints
                // became the default backend and this arm started handling the
                // ordinary compile (#8087: all 11 compiler-output-regression
                // workloads fail on exactly this, never reaching their subject).
                eprintln!("[perry-codegen] kept object: {}", plan.obj_path.display());
            } else {
                // Remove the whole private directory so assembler side-files
                // and the directory itself cannot leak (#8072).
                let _ = fs::remove_dir_all(&paths.scratch_dir);
            }
            Ok(finish_object(obj, &plan.effective_target))
        }
        Ok(mut pieces) => {
            let bytes = pieces.pop().expect("one piece");
            // `PERRY_LLVM_KEEP_IR` promises the whole scratch dir, `.o`
            // included. The clang path gets that for free because the object
            // IS a file; in-process returns bytes and would silently drop it —
            // degrading a debugging aid at exactly the moment someone is
            // debugging. Now that this backend is the default, write it.
            if policy.keep {
                let _ = fs::create_dir_all(&paths.scratch_dir);
                if let Err(e) = fs::write(&plan.obj_path, &bytes) {
                    eprintln!(
                        "[perry-codegen] could not keep {}: {e}",
                        plan.obj_path.display()
                    );
                } else {
                    eprintln!("[perry-codegen] kept object: {}", plan.obj_path.display());
                }
            }
            Ok(finish_object(bytes, &plan.effective_target))
        }
        Err(e) => {
            // Preserve the detailed backend error and its source chain.
            let error = e.context(format!(
                "in-process LLVM compile failed (PERRY_LLVM_INPROCESS).\n\
                 requested -target: {}",
                plan.effective_target
            ));

            Err(retain_failure(error))
        }
    }?;
    if let Some(entry) = &stored {
        entry.publish(&module_name, &object)?;
    }
    Ok(object)
}

#[cfg(not(feature = "llvm-inprocess"))]
fn compile_ll_inprocess_in(
    _tmp_dir: &Path,
    _ll_text: std::borrow::Cow<'_, str>,
    _target_triple: Option<&str>,
    _policy: TempFilePolicy,
    _native_roots: bool,
    _failure_retention: &FailureRetention,
) -> Result<Vec<u8>> {
    // Fail loudly rather than silently falling back: an A/B arm that asked
    // for the in-process backend must never be served the text path.
    bail!(
        "PERRY_LLVM_INPROCESS is set, but this perry was built without the \
         `llvm-inprocess` cargo feature. Rebuild with \
         `cargo build -p perry --features llvm-inprocess` (needs LLVM 23: \
         `brew install llvm`, and LLVM_SYS_231_PREFIX if llvm-config is not \
         on PATH). Native targets require this backend."
    )
}

fn compile_ll_to_object_in_with_retention(
    tmp_dir: &Path,
    ll_text: &str,
    target_triple: Option<&str>,
    policy: TempFilePolicy,
    native_roots: bool,
    failure_retention: &FailureRetention,
) -> Result<Vec<u8>> {
    compile_input_to_object_in_with_retention(
        tmp_dir,
        std::borrow::Cow::Borrowed(ll_text),
        target_triple,
        policy,
        native_roots,
        failure_retention,
    )
}

fn compile_input_to_object_in_with_retention(
    tmp_dir: &Path,
    ll_text: std::borrow::Cow<'_, str>,
    target_triple: Option<&str>,
    policy: TempFilePolicy,
    native_roots: bool,
    failure_retention: &FailureRetention,
) -> Result<Vec<u8>> {
    if inprocess_requested(native_roots) {
        return compile_ll_inprocess_in(
            tmp_dir,
            ll_text,
            target_triple,
            policy,
            native_roots,
            failure_retention,
        );
    }
    // Validate the toolchain before creating the potentially large `.ll`
    // scratch file. Unsupported clang releases should fail without leaving
    // an artifact that was never passed to the compiler.
    let clang = find_clang().context(if cfg!(windows) {
        "clang not found. Install LLVM with one of:\n\
         \n\
         \x20   winget install LLVM.LLVM       (Windows Package Manager)\n\
         \x20   choco install llvm             (Chocolatey)\n\
         \x20   scoop install llvm             (Scoop)\n\
         \n\
         or download the installer from https://github.com/llvm/llvm-project/releases\n\
         (look for LLVM-<version>-win64.exe). After installation, open a new terminal\n\
         so the updated PATH takes effect, or set PERRY_LLVM_CLANG to the full path of\n\
         clang.exe. Run `perry doctor` to verify the install."
    } else if cfg!(target_os = "macos") {
        "clang not found. Install LLVM with `brew install llvm` or install Xcode \
         command-line tools with `xcode-select --install`. Or set PERRY_LLVM_CLANG \
         to the path of clang. Run `perry doctor` to verify the install."
    } else {
        "clang not found in PATH. Install LLVM/clang via your package manager \
         (e.g. `apt install clang`, `dnf install clang`, `pacman -S clang`) or set \
         PERRY_LLVM_CLANG to the path of clang. Run `perry doctor` to verify the install."
    })?;
    ensure_supported_clang(&clang)?;
    #[cfg(feature = "target-wasi")]
    if target_triple.is_some_and(|target| target.starts_with("wasm32")) {
        crate::wasi_toolchain::check_external(&clang)?;
    }

    // #7131: content-address the `.ll` basename (clang embeds it into the
    // object on ELF). #509: keep the `.o` unique via the per-call counter.
    // #7144: put both under a directory this call owns, so the `.ll` can be
    // deleted again without racing a sibling that hashed the same IR.
    let (paths, write_pid, write_nonce) = llvm_temp_paths(tmp_dir, &ll_text);
    let LlvmTempPaths {
        scratch_dir,
        ll_path,
        obj_path,
    } = paths;
    let _cleanup = TempPathGuard::with(&scratch_dir, policy.keep);
    fs::create_dir_all(&scratch_dir)
        .with_context(|| format!("Failed to create temp dir at {}", scratch_dir.display()))?;
    write_ll_atomically(&ll_path, &ll_text, write_pid, write_nonce)?;
    drop(ll_text);
    let failed_scratch = FailedScratch::new(&scratch_dir, &ll_path, policy.keep, failure_retention);

    let mut plan = build_clang_compile_plan(
        clang.clone(),
        ll_path.clone(),
        obj_path.clone(),
        target_triple,
        policy.debug_symbols,
        native_roots,
    );
    if policy.for_speed {
        plan.optimize_for_speed();
    }
    if let Some(sanitizer) = policy.sanitizer {
        plan.watch_with(sanitizer);
    }

    // Pre-flight probe: capture clang's default Target: line once per process,
    // so we can warn early if it disagrees with the IR's triple in a way that
    // historically broke Windows builds. The actual build still succeeds via
    // the explicit -target pin below — the probe is purely informational.
    probe_clang_default_triple(&plan.clang, &plan.effective_target);

    let mut cmd = Command::new(&plan.clang);
    cmd.args(&plan.clang_args);
    // Always pass -target. Clang's behavior on a `.ll` file is "use my own
    // default target, override the module's stated triple if it differs"
    // (you can see the `warning: overriding the module target triple` log
    // when this happens). On a host where the discovered clang's default
    // is non-msvc — typically MinGW-flavored clang from MSYS2, Strawberry
    // Perl, an Anaconda env, or a Rust GNU toolchain LLVM bundle — that
    // override silently turns Perry's stated `x86_64-pc-windows-msvc`
    // module into a windows-gnu/mingw32 object. LLVM's mingw32 COFF
    // emitter then injects a `__main` reference (a libgcc/MinGW C++
    // static-init stub) into our generated `main()`. lld-link / link.exe
    // are MSVC-flavored — they don't have `__main`, so the link bombs
    // with `LNK2019: unresolved external symbol __main referenced in
    // function main`. Pinning -target to the IR's actual triple (or the
    // host default when target is None) makes clang trust the IR and
    // skips the override path.
    //
    // The CPU flag rides the same plan: by default every build gets its
    // target triple's fixed baseline (`x86-64-v3` on x86-64, `apple-m1` on
    // Apple aarch64), never the build machine's CPU; `PERRY_TARGET_CPU` (from
    // `--march` / perry.toml `[build]`) picks another CPU, `native`, or none.
    // See `cpu_tuning_arg_for` (#6125).

    log::debug!("perry-codegen: {:?}", cmd);
    let output = cmd.output().map_err(|error| {
        failed_scratch.finish(anyhow!("Failed to invoke {}: {error}", clang.display()))
    })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        // Surface the clang environment alongside the failure so the user
        // doesn't have to chase a cryptic LNK2019 / "unresolved external
        // symbol" up the toolchain. We probe `clang --version` once on
        // failure so the working path stays single-shellout.
        let clang_version = Command::new(&clang)
            .arg("--version")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "(unable to query --version)".to_string());
        let hint = build_clang_failure_hint(&stderr, &clang_version, &plan.effective_target);
        let error = anyhow!(
            "clang -c failed (status={}).\n\
             clang:           {}\n\
             clang --version: {}\n\
             requested -target: {}\n\
             \n\
             stderr:\n{}\n\
             {}",
            output.status,
            plan.clang.display(),
            clang_version.lines().next().unwrap_or("?"),
            plan.effective_target,
            stderr,
            hint
        );
        return Err(failed_scratch.finish(error));
    }

    if let Some(asm_path) = &plan.asm_path {
        crate::gc_map::compact_and_assemble(
            Some(&plan.clang),
            &plan.effective_target,
            asm_path,
            &obj_path,
            &plan.clang_args,
        )
        .map_err(|error| failed_scratch.finish(error))?;
    }

    let bytes = fs::read(&obj_path)
        .with_context(|| format!("Failed to read clang output at {}", obj_path.display()))
        .map_err(|error| failed_scratch.finish(error))?;

    // Clean up on success.
    //
    // #7135 could not delete the `.ll`: it had just made the name a pure
    // function of the IR, so two workers holding identical IR *shared* that
    // path and either could unlink it in the window between the other computing
    // the path and clang opening it. The consequence (#7144) was that nothing
    // ever deleted them — one file per distinct IR ever compiled, measured at
    // 29 GB on a dev box.
    //
    // The fix is not a more careful delete, it is removing the sharing: the
    // `.ll` now sits in a directory that belongs to this call, so unlinking it
    // is unobservable to anyone else and there is no window to lose. The name
    // clang records — the basename — is untouched, so emission stays
    // deterministic (#7131).
    if policy.keep {
        let _ = fs::write(&plan.stderr_remarks_path, &output.stderr);
        let metadata_path = PathBuf::from(format!("{}.compile-plan.json", plan.obj_path.display()));
        write_compile_plan_metadata(&plan, &metadata_path)?;
        eprintln!("[perry-codegen] kept LLVM IR: {}", plan.ll_path.display());
        eprintln!("[perry-codegen] kept object:  {}", plan.obj_path.display());
        eprintln!(
            "[perry-codegen] kept compile metadata: {}",
            metadata_path.display()
        );
    } else {
        // Ours alone: `remove_dir_all` rather than unlinking the two names we
        // know about, so anything clang chose to drop beside them goes too and
        // the directory cannot survive as an empty husk.
        //
        // Unconditional, including under `PERRY_DEBUG_SYMBOLS`: `-g` records
        // nothing about this path, measured — see `TEMP_NONCE_COUNTER`.
        let _ = fs::remove_dir_all(&scratch_dir);
    }

    Ok(finish_object(bytes, &plan.effective_target))
}

fn finish_object(mut bytes: Vec<u8>, target: &str) -> Vec<u8> {
    // A musl perry names its own programs `-linux-gnu` too.
    if !cfg!(any(debug_assertions, target_env = "musl"))
        && perry_gc_effects::callsite_cfi::applies_to(target)
    {
        perry_gc_effects::callsite_cfi::compact_object(&mut bytes);
    }
    bytes
}

/// Compile a module that was split into codegen units (#5391) to a SINGLE
/// object file's bytes. Each unit `.ll` (from `LlModule::render_codegen_units`)
/// is compiled independently by `clang -c` — bounding peak compiler memory to
/// roughly one unit's worth instead of the whole module — and the resulting
/// objects are merged with a partial link (`ld -r`) into one object, preserving
/// `compile_module`'s single-`Vec<u8>` contract and the existing one-object
/// link path. Units are compiled sequentially so peak RSS stays at one unit.
pub fn compile_units_to_object(units: &[String], target_triple: Option<&str>) -> Result<Vec<u8>> {
    match units {
        [] => return compile_ll_to_object("", target_triple),
        [only] => return compile_ll_to_object(only, target_triple),
        _ => {}
    }

    // Units are independent clang invocations, so compile them concurrently.
    // Measured before this: the 13 MB Claude Code bundle spent 4,939 s wall
    // against 4,672 s user — the split existed for memory (#5391) but the
    // clang phase, which dominates, ran one unit at a time.
    //
    // Concurrency is BOUNDED rather than one-thread-per-unit: each job parses
    // a multi-hundred-megabyte translation unit, so unbounded fan-out trades
    // wall time for an OOM (and would undo the peak-memory win the split was
    // introduced for). See [`crate::workers::unit_workers`].
    let jobs = crate::workers::unit_workers().min(units.len());

    // The root backend is a per-module decision stored on the producer thread.
    // Unit workers must receive it explicitly: fresh threads start with the
    // thread-local target/override cells unset and would otherwise silently
    // compile precise-root IR without RS4GC or a compact map (#8070).
    let native_roots = crate::codegen::helpers::scan_roots();
    let mut compiled: Vec<Option<Result<Vec<u8>>>> = (0..units.len()).map(|_| None).collect();
    if jobs <= 1 {
        for (i, unit) in units.iter().enumerate() {
            compiled[i] = Some(compile_ll_to_object_with_native_roots(
                unit,
                target_triple,
                native_roots,
            ));
        }
    } else {
        let slots: Vec<std::sync::Mutex<Option<Result<Vec<u8>>>>> = (0..units.len())
            .map(|_| std::sync::Mutex::new(None))
            .collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let store = crate::unit_cache::current();
        std::thread::scope(|scope| {
            for _ in 0..jobs {
                scope.spawn(|| {
                    let _store = crate::unit_cache::enter(store.clone());
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= units.len() {
                            break;
                        }
                        let out = compile_ll_to_object_with_native_roots(
                            &units[i],
                            target_triple,
                            native_roots,
                        );
                        *slots[i].lock().expect("codegen-unit slot poisoned") = Some(out);
                    }
                });
            }
        });
        for (i, slot) in slots.into_iter().enumerate() {
            compiled[i] = slot.into_inner().expect("codegen-unit slot poisoned");
        }
    }

    let mut objs: Vec<Vec<u8>> = Vec::with_capacity(units.len());
    for (i, result) in compiled.into_iter().enumerate() {
        objs.push(
            result
                .expect("every codegen unit is compiled")
                .with_context(|| {
                    format!("codegen unit {}/{} failed to compile", i + 1, units.len())
                })?,
        );
    }
    merge_unit_objects(&objs)
}

/// Compile a lazy producer with at most one queued text per worker. Input
/// indices fix object merge order regardless of worker completion order.
pub(crate) fn compile_streamed_units_to_object(
    units: impl ExactSizeIterator<Item = String>,
    target_triple: Option<&str>,
) -> Result<Vec<u8>> {
    let total = units.len();
    if total == 0 {
        return compile_owned_ll_to_object(String::new(), target_triple);
    }
    let jobs = crate::workers::unit_workers().max(1).min(total);
    let native_roots = crate::codegen::helpers::scan_roots();
    let (sender, receiver) = std::sync::mpsc::sync_channel::<(usize, String)>(jobs);
    let receiver = std::sync::Arc::new(std::sync::Mutex::new(receiver));
    let (results, completed) = std::sync::mpsc::channel();
    let store = crate::unit_cache::current();
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            let receiver = std::sync::Arc::clone(&receiver);
            let results = results.clone();
            let store = store.clone();
            scope.spawn(move || {
                let _store = crate::unit_cache::enter(store);
                loop {
                    let Ok((index, text)) =
                        receiver.lock().expect("text unit queue poisoned").recv()
                    else {
                        break;
                    };
                    let result =
                        compile_owned_ll_with_native_roots(text, target_triple, native_roots);
                    if results.send((index, result)).is_err() {
                        break;
                    }
                }
            });
        }
        // Workers own the receiving end. If they unwind, a producer blocked
        // on the bounded queue wakes instead of retaining its own receiver.
        drop(receiver);
        drop(results);
        for (index, text) in units.enumerate() {
            if sender.send((index, text)).is_err() {
                break;
            }
        }
        drop(sender);
    });
    let mut objects: Vec<Option<Result<Vec<u8>>>> = (0..total).map(|_| None).collect();
    for (index, object) in completed {
        objects[index] = Some(object);
    }
    let objects: Vec<_> = objects
        .into_iter()
        .enumerate()
        .map(|(index, object)| {
            object
                .expect("every text unit is compiled")
                .with_context(|| format!("codegen unit {}/{} failed to compile", index + 1, total))
        })
        .collect::<Result<_>>()?;
    if objects.len() == 1 {
        return Ok(objects.into_iter().next().expect("one object"));
    }
    merge_unit_objects(&objects)
}

/// Combine already-compiled codegen-unit objects into one linker input.
/// Mach-O and ELF use a relocatable partial link (`ld -r`). COFF has no
/// equivalent, so its objects go into a static archive, whatever the host; the
/// final linker (MSVC `link` or `lld-link`) accepts that archive anywhere it
/// accepts the former single object.
/// Shared by the text path above and the native construction path
/// (`native_emit::compile_module_units_native`).
pub(crate) fn merge_unit_objects(objs: &[Vec<u8>]) -> Result<Vec<u8>> {
    let tmp_dir = env::temp_dir();
    let pid = std::process::id();
    let nonce = TEMP_NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);

    let keep = env::var_os("PERRY_LLVM_KEEP_IR").is_some();
    let mut cleanup = TempPathGuard::new(keep);
    let mut obj_paths: Vec<PathBuf> = Vec::with_capacity(objs.len());
    for (i, bytes) in objs.iter().enumerate() {
        let p = tmp_dir.join(crate::debug_units::unit_object_name(nonce, i));
        cleanup.push(&p);
        fs::write(&p, bytes)
            .with_context(|| format!("failed to write codegen-unit object {}", p.display()))?;
        obj_paths.push(p);
    }

    let archiver = linker_partial::coff_unit_archiver(objs);
    let extension = if archiver.is_some() { "lib" } else { "o" };
    let combined = tmp_dir.join(format!("perry_cgu_{pid}_{nonce}_combined.{extension}"));
    cleanup.push(&combined);

    let mut cmd;
    let operation;
    let mut hint = "";
    // Only ld64's output refers back to the unit objects (its debug map).
    #[cfg(not(target_os = "windows"))]
    let mut ld64 = false;
    match archiver {
        Some(tool) => {
            cmd = Command::new(&tool);
            cmd.arg(format!("/OUT:{}", combined.display()));
            operation = format!("COFF archive `{tool}`");
            if !cfg!(target_os = "windows") {
                hint =
                    " (COFF codegen units: install LLVM, or point PERRY_LLVM_LIB at an llvm-lib)";
            }
        }
        #[cfg(target_os = "windows")]
        None => unreachable!("a Windows host archives every module's units"),
        #[cfg(not(target_os = "windows"))]
        None => {
            let tool;
            (tool, ld64, hint) = unix_partial_linker(objs);
            cmd = Command::new(&tool);
            cmd.arg("-r").arg("-o").arg(&combined);
            // Apple's ld64 turns private-extern (hidden) symbols into local ones in a
            // relocatable link unless told to keep them. A hidden definition must stay
            // visible to the other objects of the final link: the static shape-seed
            // object (`_perry_static_shape_seeds.o`) references ConstFn bodies'
            // `$info` records, which are emitted `hidden` for exactly that reason.
            // Without this flag a module split into codegen units links only when it
            // is not split. GNU ld and lld already keep hidden symbols global, and
            // reject the flag.
            if ld64 {
                cmd.arg("-keep_private_externs");
            }
            operation = format!("partial link `{tool} -r`");
        }
    }
    cmd.args(&obj_paths);
    let out = cmd
        .output()
        .with_context(|| format!("failed to invoke {operation}{hint}"))?;
    let result = if out.status.success() {
        #[cfg(not(target_os = "windows"))]
        if ld64 && !keep && crate::debug_units::retain(&obj_paths) {
            cleanup.release(&obj_paths);
        }
        fs::read(&combined)
            .with_context(|| format!("failed to read merged object {}", combined.display()))
    } else {
        Err(anyhow!(
            "{} of {} codegen units failed (status={}).\nstderr:\n{}",
            operation,
            objs.len(),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ))
    };

    // `cleanup` removes the merged output on every exit, including the early
    // `?` returns above (#11495), and the objects unless `retain` took them.
    result
}

fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_string_array(values: &[String]) -> String {
    let mut out = String::from("[");
    for (idx, value) in values.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        out.push_str(&json_string(value));
    }
    out.push(']');
    out
}

fn json_optional_string(value: Option<&str>) -> String {
    value.map(json_string).unwrap_or_else(|| "null".to_string())
}

fn write_compile_plan_metadata(plan: &ClangCompilePlan, path: &Path) -> Result<()> {
    let text = format!(
        concat!(
            "{{\n",
            "  \"schema_version\": 1,\n",
            "  \"clang_path\": {},\n",
            "  \"effective_target\": {},\n",
            "  \"clang_args\": {},\n",
            "  \"analysis_clang_args\": {},\n",
            "  \"native_tuning_arg\": {},\n",
            "  \"llvm_ir_path\": {},\n",
            "  \"object_path\": {},\n",
            "  \"stderr_remarks_path\": {}\n",
            "}}\n"
        ),
        json_string(&plan.clang.display().to_string()),
        json_string(&plan.effective_target),
        json_string_array(&plan.clang_args),
        json_string_array(&plan.analysis_clang_args),
        json_optional_string(plan.native_tuning_arg.as_deref()),
        json_string(&plan.ll_path.display().to_string()),
        json_string(&plan.obj_path.display().to_string()),
        json_string(&plan.stderr_remarks_path.display().to_string()),
    );
    fs::write(path, text).with_context(|| {
        format!(
            "Failed to write compile-plan metadata at {}",
            path.display()
        )
    })
}

/// Once-per-process probe of clang's default `Target:` line. When the
/// default disagrees with the triple Perry is about to pass via `-target`
/// in a way that historically broke builds (specifically: a non-msvc
/// clang default on a Windows host targeting msvc), print a one-line
/// informational note pointing the user at `PERRY_LLVM_CLANG` /
/// `LLVM.LLVM`. The build itself proceeds normally — this is just a
/// heads-up so a "tricky" failure surfaces as a clear note up front
/// instead of a downstream link error.
///
/// Suppress with `PERRY_NO_CLANG_PROBE=1` (CI / scripted builds).
fn probe_clang_default_triple(clang: &Path, requested_triple: &str) {
    if env::var_os("PERRY_NO_CLANG_PROBE").is_some() {
        return;
    }
    let default_triple = CLANG_PROBE
        .get_or_init(|| {
            let out = Command::new(clang).arg("--version").output().ok()?;
            let text = String::from_utf8(out.stdout).ok()?;
            text.lines()
                .find(|l| l.trim_start().starts_with("Target:"))
                .map(|l| {
                    l.trim_start()
                        .trim_start_matches("Target:")
                        .trim()
                        .to_string()
                })
        })
        .as_deref();

    let Some(default) = default_triple else {
        return;
    };

    // Only warn when the host is Windows and clang's default is GNU/MinGW
    // but we're targeting msvc. Any other mismatch (e.g. cross-compile)
    // is intentional and not a sign of a broken install.
    let host_is_windows = cfg!(target_os = "windows");
    let want_msvc = requested_triple.contains("windows-msvc");
    let have_gnu = default.contains("windows-gnu")
        || default.contains("mingw")
        || default.contains("w64-mingw");
    if host_is_windows && want_msvc && have_gnu {
        eprintln!(
            "  note: clang default is `{}` (MinGW/GNU); Perry is forcing -target {} \
             so the link stays MSVC-flavored.\n        \
             If anything below fails, install msvc-default LLVM (winget install LLVM.LLVM) \
             or set PERRY_LLVM_CLANG.",
            default, requested_triple
        );
    }
}

/// Build a human-readable hint paragraph appended to a `clang -c` failure.
/// Pattern-matches the stderr against the failure shapes we know about and
/// produces an actionable next step, so a user reading the error doesn't
/// have to interpret raw lld-link / clang messages.
fn build_clang_failure_hint(stderr: &str, clang_version: &str, requested_triple: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let lower = stderr.to_lowercase();
    let version_line = clang_version.lines().next().unwrap_or("");
    let clang_default_triple = clang_version
        .lines()
        .find(|l| l.trim_start().starts_with("Target:"))
        .map(|l| {
            l.trim_start()
                .trim_start_matches("Target:")
                .trim()
                .to_string()
        });

    let mingw_clang = clang_default_triple
        .as_deref()
        .map(|t| t.contains("windows-gnu") || t.contains("mingw") || t.contains("w64-mingw"))
        .unwrap_or(false);

    if cfg!(target_os = "windows") && mingw_clang {
        lines.push(format!(
            "Hint: the clang on PATH defaults to {} (a MinGW/GNU toolchain). \
             Perry now pins -target to {} so the .o is msvc-flavored, but if your \
             clang install lacks the msvc backend support, pick a clang built for msvc:",
            clang_default_triple
                .as_deref()
                .unwrap_or("a non-msvc target"),
            requested_triple
        ));
        lines.push("  - winget install LLVM.LLVM        (Windows Package Manager)".to_string());
        lines.push("  - choco install llvm              (Chocolatey)".to_string());
        lines.push(
            "  - https://github.com/llvm/llvm-project/releases (LLVM-<ver>-win64.exe)".to_string(),
        );
        lines.push(
            "Then either put it first on PATH, or set PERRY_LLVM_CLANG to its full path."
                .to_string(),
        );
    } else if lower.contains("overriding the module target triple") {
        lines.push(format!(
            "Hint: clang ({}) is overriding the module target triple. \
             Perry passes -target {} explicitly; if you see this message after the fix, \
             your clang may not support that target — install LLVM.LLVM or set PERRY_LLVM_CLANG.",
            version_line, requested_triple
        ));
    } else if lower.contains("unable to find library") || lower.contains("library not found") {
        lines.push(format!(
            "Hint: clang couldn't find a system library. Check that the platform SDK is installed \
             (Visual Studio Build Tools on Windows, Xcode CLT on macOS, libc6-dev/build-essential \
             on Linux). Requested target: {}.",
            requested_triple
        ));
    } else {
        lines.push(format!(
            "If the failure is a triple/ABI mismatch, set PERRY_LLVM_CLANG to a clang whose \
             default Target: matches {} (run `perry doctor` to verify).",
            requested_triple
        ));
    }
    lines.join("\n")
}

/// Oldest clang release that accepts Perry's opaque-pointer LLVM IR without
/// an opt-in flag.
pub const MINIMUM_CLANG_MAJOR: u32 = 15;

/// Return the complete `clang --version` output, preferring stdout but
/// accepting wrappers that write their version banner to stderr.
pub fn clang_version_output(clang: &Path) -> Option<String> {
    let output = Command::new(clang).arg("--version").output().ok()?;
    select_clang_version_output(
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    )
}

fn select_clang_version_output(stdout: &str, stderr: &str) -> Option<String> {
    let stdout = stdout.trim();
    let stderr = stderr.trim();
    if parse_clang_major_version(stdout).is_some() {
        return Some(stdout.to_string());
    }
    if parse_clang_major_version(stderr).is_some() {
        return Some(stderr.to_string());
    }
    if !stdout.is_empty() {
        return Some(stdout.to_string());
    }
    (!stderr.is_empty()).then(|| stderr.to_string())
}

/// Parse the major release from standard clang version banners, including
/// distro-prefixed and Apple clang variants.
pub fn parse_clang_major_version(version_output: &str) -> Option<u32> {
    version_output.lines().find_map(|line| {
        let marker = "clang version ";
        let start = line.find(marker)? + marker.len();
        let digits: String = line[start..]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect();
        if digits.is_empty() {
            None
        } else {
            digits.parse().ok()
        }
    })
}

fn clang_major_version(clang: &Path) -> Option<u32> {
    clang_version_output(clang).and_then(|output| parse_clang_major_version(&output))
}

fn ensure_supported_clang(clang: &Path) -> Result<()> {
    ensure_supported_clang_major(clang, clang_major_version(clang))
}

fn ensure_supported_clang_major(clang: &Path, major: Option<u32>) -> Result<()> {
    let Some(major) = major else {
        // Some toolchain wrappers do not expose a conventional version
        // banner. Let the real compilation attempt decide whether they work.
        return Ok(());
    };
    if major < MINIMUM_CLANG_MAJOR {
        bail!(
            "clang at `{}` is too old ({} < {}). Perry emits opaque-pointer LLVM IR, \
             which requires clang {} or newer. Install clang-{}+ and put it first on \
             PATH, or set PERRY_LLVM_CLANG to a supported clang binary.",
            clang.display(),
            major,
            MINIMUM_CLANG_MAJOR,
            MINIMUM_CLANG_MAJOR,
            MINIMUM_CLANG_MAJOR,
        );
    }
    Ok(())
}

fn select_clang_candidate_with<F>(
    candidates: impl IntoIterator<Item = PathBuf>,
    mut version_probe: F,
) -> Option<PathBuf>
where
    F: FnMut(&Path) -> Option<u32>,
{
    let mut fallback = None;
    for candidate in candidates {
        if fallback.is_none() {
            fallback = Some(candidate.clone());
        }
        if version_probe(&candidate).is_some_and(|major| major >= MINIMUM_CLANG_MAJOR) {
            return Some(candidate);
        }
    }
    fallback
}

pub fn find_clang() -> Option<PathBuf> {
    // Honor explicit override first — useful on systems with multiple clang
    // installs (e.g. Homebrew LLVM vs Xcode).
    if let Ok(p) = env::var("PERRY_LLVM_CLANG") {
        let candidate = PathBuf::from(p);
        if candidate.exists() {
            return Some(candidate);
        }
    }

    let mut candidates = Vec::new();
    // Keep the ordinary PATH spelling first when it is already supported.
    // If it points to clang 14 (Ubuntu 22.04), candidate selection continues
    // through versioned Debian/Ubuntu binaries before falling back to it.
    if let Some(candidate) = which_path("clang") {
        candidates.push(candidate);
    }
    for major in (MINIMUM_CLANG_MAJOR..=40).rev() {
        if let Some(candidate) = which_path(&format!("clang-{major}")) {
            if !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
    }
    // Keep old versioned-only installations discoverable so doctor/compiler
    // can report "too old" instead of the misleading "clang not found".
    for major in (3..MINIMUM_CLANG_MAJOR).rev() {
        if let Some(candidate) = which_path(&format!("clang-{major}")) {
            if !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
    }

    // Check well-known install locations.
    #[cfg(windows)]
    {
        // Standalone LLVM installer (llvm.org)
        let standalone = PathBuf::from(r"C:\Program Files\LLVM\bin\clang.exe");
        if standalone.exists() {
            candidates.push(standalone);
        }
        // MSVC Build Tools bundled clang (via "C++ Clang Compiler" component)
        if let Some(path) = find_msvc_bundled_clang() {
            candidates.push(path);
        }
    }
    #[cfg(not(windows))]
    {
        // Homebrew on macOS, ROCm / distro LLVM on Linux.
        for prefix in &[
            "/opt/homebrew/opt/llvm/bin",
            "/usr/local/opt/llvm/bin",
            "/usr/lib64/rocm/llvm/bin",
            "/usr/lib/llvm-19/bin",
            "/usr/lib/llvm-18/bin",
            "/usr/lib/llvm-17/bin",
        ] {
            let candidate = PathBuf::from(prefix).join("clang");
            if candidate.exists() && is_executable(&candidate) {
                candidates.push(candidate);
            }
        }
        for major in (MINIMUM_CLANG_MAJOR..=40).rev() {
            let candidate = PathBuf::from(format!("/usr/lib/llvm-{major}/bin/clang"));
            if candidate.exists() && is_executable(&candidate) && !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
        for major in (3..MINIMUM_CLANG_MAJOR).rev() {
            let candidate = PathBuf::from(format!("/usr/lib/llvm-{major}/bin/clang"));
            if candidate.exists() && is_executable(&candidate) && !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        }
    }

    select_clang_candidate_with(candidates, clang_major_version)
}

/// Search for clang.exe bundled with Visual Studio Build Tools / Community.
/// The "C++ Clang Compiler for Windows" workload component installs it at:
///   <VS install>/VC/Tools/Llvm/x64/bin/clang.exe
#[cfg(windows)]
fn msvc_vswhere_installation_path_args() -> [&'static str; 8] {
    [
        "-products",
        "*",
        // Without the VC tools filter, `-latest` can select Management Studio.
        "-requires",
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "-latest",
        "-property",
        "installationPath",
        "-nologo",
    ]
}

#[cfg(windows)]
fn find_msvc_bundled_clang() -> Option<PathBuf> {
    let vswhere_paths = [
        PathBuf::from(r"C:\Program Files (x86)\Microsoft Visual Studio\Installer\vswhere.exe"),
        PathBuf::from(r"C:\Program Files\Microsoft Visual Studio\Installer\vswhere.exe"),
    ];
    for vswhere in &vswhere_paths {
        if !vswhere.exists() {
            continue;
        }
        let output = std::process::Command::new(vswhere)
            .args(msvc_vswhere_installation_path_args())
            .output()
            .ok()?;
        let install_path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if install_path.is_empty() {
            continue;
        }
        // Check x64 first, then ARM64
        for arch in &["x64", "ARM64"] {
            let candidate = PathBuf::from(&install_path)
                .join("VC")
                .join("Tools")
                .join("Llvm")
                .join(arch)
                .join("bin")
                .join("clang.exe");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

fn which_path(name: &str) -> Option<PathBuf> {
    let path_var = match env::var_os("PATH") {
        Some(p) => p,
        None => return None,
    };
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.exists() && is_executable(&candidate) {
            return Some(candidate);
        }
        // On Windows, executables have .exe extension
        #[cfg(windows)]
        {
            let with_exe = dir.join(format!("{}.exe", name));
            if with_exe.exists() && is_executable(&with_exe) {
                return Some(with_exe);
            }
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.exists()
}

/// Clang discovery, version preflight, compile-plan shaping, and temp-path
/// naming. A sibling file only because of the 2,000-line cap; `use super::*`
/// gives it the same view of this module as the block above.
#[cfg(test)]
#[path = "linker_tests.rs"]
mod tests;

/// Temp-file *lifecycle* — who owns the `.ll`, and when it is removed (#7144).
/// A sibling file only because of the 2,000-line cap; `use super::*` gives it
/// the same view of this module as the block above.
#[cfg(test)]
#[path = "linker_temp_lifecycle_tests.rs"]
mod linker_temp_lifecycle_tests;

#[cfg(test)]
mod base_rewrite_pipeline_tests {
    use super::*;

    const CHILD: &str = "PERRY_BASE_REWRITE_PIPELINE_CHILD";
    const NAME: &str =
        "linker::base_rewrite_pipeline_tests::codegen_pipeline_has_no_base_rewriting_pass";
    const LOOP_IR: &str = "define void @walk(ptr %p, i64 %n) {\nentry:\n  br label %loop\nloop:\n  %i = phi i64 [ 3, %entry ], [ %next, %loop ]\n  %back = sub i64 %i, 3\n  %from = getelementptr i64, ptr %p, i64 %back\n  %v = load i64, ptr %from\n  %to = getelementptr i64, ptr %p, i64 %i\n  store i64 %v, ptr %to\n  %next = add i64 %i, 1\n  %more = icmp ult i64 %next, %n\n  br i1 %more, label %loop, label %done\ndone:\n  ret void\n}\n";

    /// The IR-level passes of the codegen pipeline (everything LLVM runs on
    /// IR after perry's own pipeline and before instruction selection), as
    /// `-debug-pass=Structure` prints them, for one target.
    fn ir_passes_before_selection(triple: &str) -> Vec<String> {
        let exe = std::env::current_exe().unwrap();
        let out = std::process::Command::new(exe)
            .args(["--exact", NAME, "--nocapture", "--test-threads=1"])
            .env(CHILD, triple)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            out.status.success(),
            "the child compile failed for {triple}:\n{text}"
        );
        let mut passes = Vec::new();
        let mut inside = false;
        for line in text.lines() {
            let name = line.trim();
            if name == "ModulePass Manager" {
                inside = true;
                passes.clear();
                continue;
            }
            if inside {
                if name.contains("Instruction Selection") {
                    return passes;
                }
                passes.push(name.to_string());
            }
        }
        panic!(
            "no pass structure up to instruction selection in the child's output for {triple}:\n{text}"
        );
    }

    fn child(triple: &str) {
        let dir = std::env::temp_dir();
        let plan = build_clang_compile_plan(
            PathBuf::from("clang"),
            dir.join("perry_base_rewrite_pipeline.ll"),
            dir.join("perry_base_rewrite_pipeline.o"),
            Some(triple),
            false,
            false,
        );
        let mut args = plan.clang_args.clone();
        args.extend(["-mllvm".to_string(), "-debug-pass=Structure".to_string()]);
        crate::inprocess::compile_ll_to_object_inprocess(
            LOOP_IR,
            &plan.effective_target,
            &args,
            "perry_base_rewrite_pipeline",
            false,
        )
        .unwrap();
    }

    #[test]
    fn the_options_name_both_passes() {
        assert_eq!(base_rewrite_off_options(false, false), ["-disable-lsr"]);
        assert_eq!(
            base_rewrite_off_options(false, true),
            ["-disable-lsr", "-aarch64-enable-gep-opt=false"]
        );
        assert!(base_rewrite_off_options(true, true).is_empty());
        assert!(
            targets_aarch64("aarch64-unknown-linux-gnu") && targets_aarch64("arm64-apple-macosx")
        );
        assert!(!targets_aarch64("x86_64-unknown-linux-gnu"));
    }

    /// Compiled in a child process through the real plan and the real
    /// process-global option setup, without roots. The pass list is pinned: a
    /// pass that a new LLVM adds before instruction selection fails here and
    /// has to be judged (can it replace an address base?) before the list
    /// moves.
    #[test]
    fn codegen_pipeline_has_no_base_rewriting_pass() {
        if let Ok(triple) = std::env::var(CHILD) {
            return child(&triple);
        }
        for (triple, pinned) in [
            ("x86_64-unknown-linux-gnu", PINNED_X86_64),
            ("aarch64-unknown-linux-gnu", PINNED_AARCH64),
        ] {
            let passes = ir_passes_before_selection(triple);
            for banned in [
                "Loop Strength Reduction",
                "Split GEPs to a variable base and a constant offset",
            ] {
                assert!(
                    !passes.iter().any(|p| p == banned),
                    "{triple}: `{banned}` runs on code compiled without roots:\n{}",
                    passes.join("\n")
                );
            }
            let pinned: Vec<&str> = pinned
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            assert_eq!(
                passes,
                pinned,
                "{triple}: the IR-level codegen passes changed; the list now is:\n{}",
                passes.join("\n")
            );
        }
    }

    const PINNED_X86_64: &str = "
        FunctionPass Manager
        Dominator Tree Construction
        Basic Alias Analysis (stateless AA impl)
        Function Alias Analysis Results
        ObjC ARC contraction
        Pre-ISel Intrinsic Lowering
        FunctionPass Manager
        Expand IR instructions
        Expand Atomic instructions
        Lower AMX intrinsics
        Lower AMX type for load/store
        Dominator Tree Construction
        Basic Alias Analysis (stateless AA impl)
        Lower Garbage Collection Instructions
        Shadow Stack GC Lowering
        Remove unreachable blocks from the CFG
        Natural Loop Information
        Post-Dominator Tree Construction
        Branch Probability Analysis
        Block Frequency Analysis
        Constant Hoisting
        Replace intrinsics with calls to vector library
        Lazy Branch Probability Analysis
        Lazy Block Frequency Analysis
        Optimization Remark Emitter
        Partially inline calls to library functions
        Instrument function entry/exit with calls to e.g. mcount() (post inlining)
        Scalarize Masked Memory Intrinsics
        Expand reduction intrinsics
        Interleaved Access Pass
        X86 Partial Reduction
        Expand indirectbr instructions
        Natural Loop Information
        Post-Dominator Tree Construction
        Branch Probability Analysis
        Block Frequency Analysis
        CodeGen Prepare
        Dominator Tree Construction
        Exception handling preparation
        Prepare inline asm insts
        Safe Stack instrumentation pass
        Insert stack protectors
        Basic Alias Analysis (stateless AA impl)
        Function Alias Analysis Results
        Natural Loop Information
        Post-Dominator Tree Construction
        Branch Probability Analysis
        Assignment Tracking Analysis
        Lazy Branch Probability Analysis
        Lazy Block Frequency Analysis
    ";
    const PINNED_AARCH64: &str = "
        FunctionPass Manager
        Dominator Tree Construction
        Basic Alias Analysis (stateless AA impl)
        Function Alias Analysis Results
        ObjC ARC contraction
        Pre-ISel Intrinsic Lowering
        FunctionPass Manager
        Expand IR instructions
        Expand Atomic instructions
        SVE intrinsics optimizations
        FunctionPass Manager
        Dominator Tree Construction
        FunctionPass Manager
        Simplify the CFG
        Dominator Tree Construction
        Natural Loop Information
        Canonicalize natural loops
        Lazy Branch Probability Analysis
        Lazy Block Frequency Analysis
        Optimization Remark Emitter
        Scalar Evolution Analysis
        Loop Data Prefetch
        Falkor HW Prefetch Fix
        Basic Alias Analysis (stateless AA impl)
        Lower Garbage Collection Instructions
        Shadow Stack GC Lowering
        Remove unreachable blocks from the CFG
        Natural Loop Information
        Post-Dominator Tree Construction
        Branch Probability Analysis
        Block Frequency Analysis
        Constant Hoisting
        Replace intrinsics with calls to vector library
        Lazy Branch Probability Analysis
        Lazy Block Frequency Analysis
        Optimization Remark Emitter
        Partially inline calls to library functions
        Instrument function entry/exit with calls to e.g. mcount() (post inlining)
        Scalarize Masked Memory Intrinsics
        Expand reduction intrinsics
        Stack Safety Analysis
        FunctionPass Manager
        Dominator Tree Construction
        Natural Loop Information
        Scalar Evolution Analysis
        Stack Safety Local Analysis
        FunctionPass Manager
        Dominator Tree Construction
        Basic Alias Analysis (stateless AA impl)
        Function Alias Analysis Results
        AArch64 Stack Tagging
        Natural Loop Information
        Loop Pass Manager
        SVE Shuffle Optimizations
        Complex Deinterleaving Pass
        Function Alias Analysis Results
        Memory SSA
        Interleaved Load Combine Pass
        Dominator Tree Construction
        Interleaved Access Pass
        Natural Loop Information
        Type Promotion
        Post-Dominator Tree Construction
        Branch Probability Analysis
        Block Frequency Analysis
        CodeGen Prepare
        Dominator Tree Construction
        Exception handling preparation
        AArch64 Promote Constant
        FunctionPass Manager
        Dominator Tree Construction
        FunctionPass Manager
        Merge internal globals
        Prepare inline asm insts
        Safe Stack instrumentation pass
        Insert stack protectors
        Analysis containing CSE Info
        Dominator Tree Construction
        Natural Loop Information
        Post-Dominator Tree Construction
        Branch Probability Analysis
        Basic Alias Analysis (stateless AA impl)
        Function Alias Analysis Results
        IRTranslator
        AArch64O0PreLegalizerCombiner
        Localizer
        Analysis containing CSE Info
        Analysis for ComputingKnownBits
        Legalizer
        AArch64PostLegalizerLowering
        RegBankSelect
        Analysis for ComputingKnownBits
        Lazy Branch Probability Analysis
        Lazy Block Frequency Analysis
        InstructionSelect
        ResetMachineFunction
        Assignment Tracking Analysis
    ";
}
