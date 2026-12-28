//! In-process `.ll -> .o` compilation through the LLVM C API (exp/llvm-inprocess).
//!
//! Built with `llvm-inprocess` and mandatory for targets with native stack maps.
//! Unsupported platforms may select the external compiler. Native roots are
//! published after optimization and emitted through LLVM statepoints here.
//!
//! Decision parity by construction: this module does not re-derive optimization
//! or CPU tuning. It interprets the *same* argv `build_clang_compile_plan`
//! produces for clang (`-O3`/explicit `-Os`, `-march=x86-64-v3` / `-mcpu=native`, `-mllvm
//! -inlinehint-threshold=N`, `-target <triple>`), so the two backends cannot
//! drift on a decision without drifting on the plan — which the plan's own
//! tests pin.
//!
//! On the same IR and flags this pipeline produces objects byte-identical to Homebrew
//! clang 22's `clang -c`.

mod assemble;
pub(crate) use assemble::assemble_text;
mod branch;
mod coff;
mod cold_paths;
#[cfg(test)]
mod debug_level_tests;
mod direct_object;
pub(crate) use direct_object::is_object;
#[cfg(test)]
pub(crate) use direct_object::on_the_assembly_path;
mod early_inline;
mod equivalent_shape_bodies;
mod function_layout;
mod inline_frames;
mod inline_pays;
mod loop_alignment;
mod loop_interrupt;
mod loop_speed;
mod nanbox_operands;
mod optimize_emit;
#[cfg(test)]
mod parse_ir_text_tests;
pub(crate) mod stack_checks;
mod tail_calls;
mod verify_facts_copies;
pub(crate) use optimize_emit::has_crc32c;
use optimize_emit::optimize_and_emit;

use std::ffi::CString;
use std::sync::Once;

use anyhow::{Result, anyhow};
use inkwell::OptimizationLevel;
use inkwell::context::Context;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::{
    CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine, TargetTriple,
};

/// Test seam: parse `ll_text`, run `passes` for `effective_target` with the
/// machine and data layout `optimize_and_emit` uses, verify, and return the IR.
#[cfg(test)]
pub(crate) fn ir_after_passes(
    ll_text: &str,
    effective_target: &str,
    module_name: &str,
    passes: &str,
) -> Result<String> {
    global_init(&[]);
    let context = Context::create();
    let module = parse_ir_text(&context, ll_text, module_name)?;
    let triple = TargetTriple::create(effective_target);
    let target = Target::from_triple(&triple)
        .map_err(|e| anyhow!("no LLVM target for `{effective_target}`: {e}"))?;
    let tm = target
        .create_target_machine(
            &triple,
            default_cpu_for_triple(effective_target),
            "",
            OptimizationLevel::None,
            RelocMode::PIC,
            CodeModel::Default,
        )
        .ok_or_else(|| anyhow!("failed to create TargetMachine for `{effective_target}`"))?;
    module.set_triple(&triple);
    set_gc_data_layout(&module, &tm);
    module
        .verify()
        .map_err(|e| anyhow!("LLVM verifier rejected the module:\n{}", e))?;
    module
        .run_passes(passes, &tm, PassBuilderOptions::create())
        .map_err(|e| anyhow!("`{passes}` failed:\n{}", e))?;
    module
        .verify()
        .map_err(|e| anyhow!("LLVM verifier rejected the module after `{passes}`:\n{}", e))?;
    Ok(module.print_to_string().to_string())
}

fn set_gc_data_layout(module: &inkwell::module::Module<'_>, tm: &TargetMachine) {
    let layout = tm.get_target_data().get_data_layout();
    let layout = crate::linker::gc_data_layout(&layout.as_str().to_string_lossy());
    // Through inkwell, not `LLVMSetDataLayout`: the module caches a pointer to
    // its layout string, which a direct C call would free under it.
    let layout = inkwell::targets::TargetData::create(&layout).get_data_layout();
    module.set_data_layout(&layout);
}

/// One-time process-global LLVM setup: target registration and `-mllvm`
/// pass-through flags. Both are process-global in LLVM itself, which is why
/// they are applied under a `Once` and not per compile. The `-mllvm` value is
/// captured from the first compile that carries one; Perry only ever passes a
/// single, env-derived `-inlinehint-threshold` value per process, so
/// first-wins is not a narrowing. (A future per-function-opt backend must
/// replace the cl::opt mechanism entirely — noted in the experiment doc.)
static LLVM_GLOBAL_INIT: Once = Once::new();
static ANNOUNCE: Once = Once::new();

fn global_init(mllvm: &[String]) {
    LLVM_GLOBAL_INIT.call_once(|| {
        let mut mllvm = mllvm.to_vec();
        // Whatever plan the first unit of the process came with: a plan for a scan target names
        // `-disable-lsr` (`linker::base_rewrite_off_options`), and then the aarch64 option goes
        // with it. Both backends are linked.
        let keep = !mllvm.iter().any(|flag| flag == "-disable-lsr");
        for option in crate::linker::base_rewrite_off_options(keep, true) {
            if !mllvm.iter().any(|flag| flag == option) {
                mllvm.push(option.to_string());
            }
        }
        // #12633: the options of the loop interrupt poll placement.
        mllvm.extend(loop_interrupt::PLACE_SAFEPOINTS_OPTIONS.map(String::from));
        // These options affect only the WebAssembly backend. Initialize
        // them even if a native unit happens to be compiled first.
        #[cfg(feature = "target-wasi")]
        mllvm.extend(["-wasm-enable-eh".into(), "-wasm-use-legacy-eh=false".into()]);
        // Only the backends Perry can actually emit for. `initialize_all()`
        // references every LLVM target's init symbol, which makes the static
        // link pull in all ~20 backends — measured at **+86.9 MB** on the
        // `perry` binary (185.9 MB -> 98.9 MB), 47% of the whole feature
        // build, for backends nothing can reach. It was inkwell's convenient
        // default in #7301, not a considered choice; the feature was opt-in so
        // nobody paid for it.
        //
        // Perry's LLVM target surface is exactly two architectures. Every
        // triple the compile driver can produce is aarch64 (Apple platforms,
        // Android, Linux gnu/musl/ohos, and watchOS's ILP32 `arm64_32`, which
        // is still the AArch64 backend) or x86 (`x86_64`, `x86_64h`, `i686`).
        // The lone `riscv64gc` string in the tree is a unit-test assertion in
        // `gc_map.rs`, not an emission target, and wasm has its own crate
        // (`perry-codegen-wasm`) that never reaches this backend.
        //
        // A triple outside this set fails loudly at `Target::from_triple`
        // ("no LLVM target for ..."), so adding an architecture without
        // initializing its backend is a hard error, never a silent fallback.
        let cfg = InitializationConfig::default();
        Target::initialize_aarch64(&cfg);
        Target::initialize_x86(&cfg);
        // Standalone WASI (#11375): only with the off-by-default `target-wasi`
        // feature, so the shipped compiler does not carry the backend.
        #[cfg(feature = "target-wasi")]
        Target::initialize_webassembly(&cfg);
        if !mllvm.is_empty() {
            let mut argv: Vec<CString> = vec![CString::new("perry-llvm-inprocess").unwrap()];
            for flag in &mllvm {
                if let Ok(c) = CString::new(flag.as_str()) {
                    argv.push(c);
                }
            }
            let ptrs: Vec<*const std::os::raw::c_char> = argv.iter().map(|c| c.as_ptr()).collect();
            unsafe {
                llvm_sys::support::LLVMParseCommandLineOptions(
                    ptrs.len() as i32,
                    ptrs.as_ptr(),
                    std::ptr::null(),
                );
            }
        }
    });
}

/// The liveness witness ("never trust a green that cannot fail"): an A/B arm
/// claiming to be in-process must show this line on stderr.
fn announce() {
    ANNOUNCE.call_once(|| {
        let (mut major, mut minor, mut patch) = (0u32, 0u32, 0u32);
        unsafe { llvm_sys::core::LLVMGetVersion(&mut major, &mut minor, &mut patch) };
        eprintln!("perry: in-process LLVM backend active (LLVM {major}.{minor}.{patch})");
    });
}

/// Compile IR text to object bytes in-process, honoring the clang-style argv
/// from `build_clang_compile_plan`. `module_name` becomes the module
/// identifier (the deterministic content-addressed basename, mirroring #7131's
/// contract that only the IR bytes decide what lands in the object).
///
/// Returns one object (or assembly, under `-S`) per emitted piece: one
/// normally, two when the fast-emit budget split its offenders out (#10586).
/// `linker::finish_native_pieces` turns them into the single linker input.
pub fn compile_ll_to_object_inprocess(
    ll_text: impl AsRef<str>,
    effective_target: &str,
    clang_style_args: &[String],
    module_name: &str,
    native_roots: bool,
) -> Result<Vec<Vec<u8>>> {
    let (opt, mcpu_native, explicit_cpu, mllvm, emit_asm, sanitizer) =
        interpret_plan_args(clang_style_args)?;
    let context = Context::create();
    let module = parse_ir_text(&context, ll_text.as_ref(), module_name)?;
    drop(ll_text);
    // A module compiled from text as one unit reports the same phase line as
    // a split module's units (`PERRY_CODEGEN_UNIT_TIMINGS`), so one giant
    // function's RS4GC/opt/emit time is visible too.
    let unit_timings = std::env::var_os("PERRY_CODEGEN_UNIT_TIMINGS").is_some();
    let mut stats = UnitCodegenStats::default();
    let pieces = optimize_and_emit(
        &module,
        effective_target,
        opt,
        mcpu_native,
        explicit_cpu.as_deref(),
        &mllvm,
        emit_asm,
        sanitizer,
        native_roots,
        unit_timings.then_some(&mut stats),
    )?;
    if unit_timings {
        let widest = |w: &Option<(String, usize)>| {
            w.as_ref()
                .map(|(name, n)| format!("{name} {n}"))
                .unwrap_or_else(|| "-".to_string())
        };
        eprintln!(
            "[perry] codegen: {module_name}: unit 1/1: {} fns; pre-RS4GC {} instrs (widest {}); post-RS4GC {} instrs (widest {}); rs4gc {:.3}s, opt {:.3}s, emit {:.3}s",
            stats.functions,
            stats.pre_rewrite_instructions,
            widest(&stats.pre_rewrite_widest),
            stats.post_rewrite_instructions,
            widest(&stats.post_rewrite_widest),
            stats.rewrite_secs,
            stats.optimize_secs,
            stats.emit_secs,
        );
    }
    Ok(pieces)
}

/// The CPU an empty `-mcpu` means for this triple.
///
/// LLVM's `create_target_machine` with an empty CPU selects `generic`, which on
/// aarch64 is **ARMv8.0**. Clang does not do that: for an Apple arm64 triple it
/// defaults to `apple-m1` (ARMv8.5). The gap is not academic — codegen decides
/// whether to emit `llvm.aarch64.fjcvtzs` (FEAT_JSCVT, ARMv8.3+, the
/// single-instruction ECMAScript `ToInt32`) from the TRIPLE ALONE, in
/// `codegen::helpers::set_jscvt_for_target`, precisely because clang's default
/// for that triple has the feature. Handing the same IR to a `generic`
/// TargetMachine gives `LLVM ERROR: Cannot select: intrinsic
/// %llvm.aarch64.fjcvtzs` and aborts the compile.
///
/// So this is the second half of a pair: `set_jscvt_for_target` decides what to
/// EMIT from the triple, and this decides what the target can EXECUTE from the
/// same triple. They must agree. If a triple is added to one, add it to the
/// other — a mismatch is a hard abort at `-O`-time, not a silent miscompile,
/// which is the one mercy here.
fn default_cpu_for_triple(triple: &str) -> &'static str {
    let is_aarch64 = triple.starts_with("arm64") || triple.starts_with("aarch64");
    let is_apple = triple.contains("apple");
    if is_aarch64 && is_apple {
        // Matches clang's default for arm64-apple-*, and is the assumption
        // `set_jscvt_for_target` already bakes in for macOS/darwin.
        "apple-m1"
    } else {
        // Every other triple keeps LLVM's portable baseline, which is what the
        // clang path gets too when no tuning flag is passed.
        ""
    }
}

/// Interpret the plan argv. Unknown dash-flags are an error on purpose:
/// silently ignoring a flag clang would have honored is how the two
/// backends drift apart without anyone noticing.
#[allow(clippy::type_complexity)]
fn interpret_plan_args(
    clang_style_args: &[String],
) -> Result<(
    char,
    bool,
    Option<String>,
    Vec<String>,
    bool,
    Option<crate::native_mode::Sanitizer>,
)> {
    let mut opt = '0';
    // `-fsanitize=`: the passes of that sanitizer run after the optimizer.
    let mut sanitizer = None;
    // `-S` asks for assembly rather than an object. The statepoint backends
    // need it: #7314's compact-map rewriter rewrites `.llvm_stackmaps` at
    // ASSEMBLY time, where LLVM prints function addresses as symbol names, so
    // one text parser replaces Mach-O and ELF relocation parsing plus a second
    // link pass. Emitting an object here would skip that rewrite entirely.
    let mut emit_asm = false;
    let mut mcpu_native = false;
    let mut explicit_cpu: Option<String> = None;
    let mut mllvm: Vec<String> = Vec::new();
    let mut it = clang_style_args.iter().peekable();
    while let Some(a) = it.next() {
        match a.as_str() {
            // `-g` is a measured no-op on Perry IR (no DI metadata; see the
            // TEMP_NONCE_COUNTER doc block in linker.rs), matching clang.
            "-c" | "-fno-math-errno" | "-g" => {}
            // optimize_and_emit enables +exception-handling and the wasm EH
            // exception model for wasm targets, matching this clang flag.
            "-mexception-handling" => {}
            "-S" => emit_asm = true,
            "-o" | "-target" => {
                it.next();
            }
            "-mllvm" => {
                if let Some(f) = it.next() {
                    mllvm.push(f.clone());
                }
            }
            "-mcpu=native" | "-march=native" => mcpu_native = true,
            s if s.starts_with("-mcpu=") => explicit_cpu = Some(s["-mcpu=".len()..].to_string()),
            s if s.starts_with("-march=") => explicit_cpu = Some(s["-march=".len()..].to_string()),
            s if s.starts_with("-O") => opt = s.chars().nth(2).unwrap_or('0'),
            s if crate::native_mode::Sanitizer::of_clang_flag(s).is_some() => {
                sanitizer = crate::native_mode::Sanitizer::of_clang_flag(s);
            }
            s if !s.starts_with('-') => {} // input/output paths from the plan
            other => {
                return Err(anyhow!(
                    "in-process backend does not understand clang arg `{other}`; \
                     refusing to silently drop it"
                ));
            }
        }
    }
    Ok((opt, mcpu_native, explicit_cpu, mllvm, emit_asm, sanitizer))
}

/// Parse IR text into a module in `context`. Shared by the transport path
/// (whole-module text) and the native-construction path (the few-KB module
/// skeleton from `LlModule::skeleton_ir`).
pub(crate) fn parse_ir_text<'ctx>(
    context: &'ctx Context,
    ll_text: &str,
    module_name: &str,
) -> Result<inkwell::module::Module<'ctx>> {
    // inkwell 0.9's copy constructor requires (and then strips) a trailing
    // NUL. One extra copy of the IR text; fine for the transport phase.
    let mut ir = Vec::with_capacity(ll_text.len() + 1);
    ir.extend_from_slice(ll_text.as_bytes());
    ir.push(0);
    let buf = MemoryBuffer::create_from_memory_range_copy(&ir, module_name);
    drop(ir);
    // Parse with LLVMParseIRInContext2, which does NOT consume the buffer, and
    // dispose the buffer here. Inkwell's `create_module_from_ir` calls the same
    // non-consuming function under LLVM 22 but still `forget`s the buffer (it
    // was written for the consuming LLVMParseIRInContext), leaking one full
    // copy of the IR text per parse: ~42 MB per codegen unit on a large program, ~5 GiB over
    // 128 units. The parsed module does not reference the text buffer.
    let mut module = std::ptr::null_mut();
    let mut message = std::ptr::null_mut();
    // SAFETY: valid context and buffer; out-pointers are initialised by LLVM.
    let failed = unsafe {
        llvm_sys::ir_reader::LLVMParseIRInContext2(
            context.raw(),
            buf.as_mut_ptr(),
            &mut module,
            &mut message,
        )
    };
    drop(buf);
    if failed != 0 {
        let text = if message.is_null() {
            String::new()
        } else {
            // SAFETY: LLVM returns a NUL-terminated message we must dispose.
            let text = unsafe { std::ffi::CStr::from_ptr(message) }
                .to_string_lossy()
                .into_owned();
            unsafe { llvm_sys::core::LLVMDisposeMessage(message) };
            text
        };
        return Err(anyhow!("LLVM IR parse error:\n{}", text));
    }
    // SAFETY: a successful parse returns an owned module in `context`.
    Ok(unsafe { inkwell::module::Module::new(module) })
}

/// Interpret plan argv (same grammar as `compile_ll_to_object_inprocess`) and
/// run verify -> pass pipeline -> object emission on an already-built module.
/// The native construction path calls this directly. Pieces as for
/// [`compile_ll_to_object_inprocess`]; the module is edited in place when the
/// fast-emit budget splits it.
pub(crate) fn optimize_and_emit_module(
    module: &inkwell::module::Module<'_>,
    effective_target: &str,
    clang_style_args: &[String],
    native_roots: bool,
) -> Result<Vec<Vec<u8>>> {
    optimize_and_emit_module_with_stats(
        module,
        effective_target,
        clang_style_args,
        native_roots,
        None,
    )
}

/// [`optimize_and_emit_module`] that also fills `stats` (sizes before and
/// after RS4GC, widest functions, phase times, and any bounded-emission
/// fallback) for the per-unit report.
pub(crate) fn optimize_and_emit_module_with_stats(
    module: &inkwell::module::Module<'_>,
    effective_target: &str,
    clang_style_args: &[String],
    native_roots: bool,
    stats: Option<&mut UnitCodegenStats>,
) -> Result<Vec<Vec<u8>>> {
    let (opt, mcpu_native, explicit_cpu, mllvm, emit_asm, sanitizer) =
        interpret_plan_args(clang_style_args)?;
    optimize_and_emit(
        module,
        effective_target,
        opt,
        mcpu_native,
        explicit_cpu.as_deref(),
        &mllvm,
        emit_asm,
        sanitizer,
        native_roots,
        stats,
    )
}

/// Test view of an emission that cannot have split (no fast-emit offender):
/// its one piece.
#[cfg(test)]
pub(crate) fn single_piece(mut pieces: Vec<Vec<u8>>) -> Vec<u8> {
    assert_eq!(pieces.len(), 1, "expected one emitted piece");
    pieces.pop().expect("one piece")
}

/// Per-unit facts the backend learns while it works: instruction totals and
/// the widest function before and after the early inlining, and the
/// time each phase took. `native_emit` prints one line per unit from these
/// under `PERRY_CODEGEN_UNIT_TIMINGS`, so a build that is stuck in LLVM names
/// the function it is stuck on instead of a unit number (#8583).
#[derive(Debug, Default, Clone)]
pub struct UnitCodegenStats {
    pub functions: usize,
    pub pre_rewrite_instructions: usize,
    pub pre_rewrite_widest: Option<(String, usize)>,
    pub post_rewrite_instructions: usize,
    pub post_rewrite_widest: Option<(String, usize)>,
    pub rewrite_secs: f64,
    pub optimize_secs: f64,
    pub emit_secs: f64,
}

fn function_instruction_count(function: inkwell::values::FunctionValue<'_>) -> usize {
    let mut instrs = 0usize;
    for bb in function.get_basic_blocks() {
        let mut inst = bb.get_first_instruction();
        while let Some(i) = inst {
            instrs += 1;
            inst = i.get_next_instruction();
        }
    }
    instrs
}

/// (defined functions, total instructions, widest function) for a module.
/// One linear walk through the C API; a few milliseconds per ordinary unit.
fn module_instruction_census(
    module: &inkwell::module::Module<'_>,
) -> (usize, usize, Option<(String, usize)>) {
    let mut functions = 0usize;
    let mut total = 0usize;
    let mut widest: Option<(String, usize)> = None;
    let mut function = module.get_first_function();
    while let Some(f) = function {
        if f.count_basic_blocks() > 0 {
            functions += 1;
            let n = function_instruction_count(f);
            total += n;
            if widest.as_ref().is_none_or(|(_, w)| n > *w) {
                widest = Some((f.get_name().to_string_lossy().into_owned(), n));
            }
        }
        function = f.get_next_function();
    }
    (functions, total, widest)
}

/// Per-function sizes before the early inlining, for the per-unit report. Only the names
/// are retained, so this is a few bytes per function, not per instruction.
fn pre_rewrite_sizes(
    module: &inkwell::module::Module<'_>,
) -> std::collections::HashMap<String, usize> {
    let mut sizes = std::collections::HashMap::new();
    let mut function = module.get_first_function();
    while let Some(f) = function {
        if f.count_basic_blocks() > 0 {
            sizes.insert(
                f.get_name().to_string_lossy().into_owned(),
                function_instruction_count(f),
            );
        }
        function = f.get_next_function();
    }
    sizes
}
