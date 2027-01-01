//! LLVM optimize-and-emit for the in-process backend.
//!
//! Split out of `inprocess.rs` to keep that file under the 2000-line size gate.

use super::*;

/// Relocation model of the target machine: PIC everywhere, except that a
/// wasm32 target opted in with `PERRY_WASM_STATIC_RELOC=1` uses the static
/// model (no GOT-indirected globals, a plain static wasm link).
fn reloc_mode_for(effective_target: &str, wasm_static_opt_in: bool) -> RelocMode {
    if wasm_static_opt_in && effective_target.starts_with("wasm32") {
        RelocMode::Static
    } else {
        RelocMode::PIC
    }
}

/// The processor a unit is compiled for and what it has beside that, as LLVM
/// names them.
fn cpu_and_features(
    effective_target: &str,
    mcpu_native: bool,
    explicit_cpu: Option<&str>,
) -> (String, String) {
    if mcpu_native {
        return (
            TargetMachine::get_host_cpu_name()
                .to_string_lossy()
                .into_owned(),
            TargetMachine::get_host_cpu_features()
                .to_string_lossy()
                .into_owned(),
        );
    }
    let cpu = explicit_cpu.unwrap_or_else(|| default_cpu_for_triple(effective_target));
    (cpu.to_string(), String::new())
}

/// Whether the processor that the plan's arguments name for a target has the
/// CRC-32C instruction, as LLVM knows it.
pub(crate) fn has_crc32c(effective_target: &str, clang_style_args: &[String]) -> Result<bool> {
    let is_x64 = effective_target.starts_with("x86_64");
    let is_arm64 = effective_target.starts_with("aarch64")
        || (effective_target.starts_with("arm64") && !effective_target.starts_with("arm64_32"));
    if !is_x64 && !is_arm64 {
        // LLVM ends the process when it is asked for a feature it does not know.
        return Ok(false);
    }
    let (_, mcpu_native, explicit_cpu, mllvm, _, _) = interpret_plan_args(clang_style_args)?;
    global_init(&mllvm);
    let (cpu, features) = cpu_and_features(effective_target, mcpu_native, explicit_cpu.as_deref());
    // A Windows host links LLVM-C.dll, which cannot be asked. The table is
    // right on every processor.
    #[cfg(target_os = "windows")]
    return Ok(is_x64
        && features.is_empty()
        && matches!(cpu.as_str(), "x86-64-v2" | "x86-64-v3" | "x86-64-v4"));
    #[cfg(not(target_os = "windows"))]
    {
        let triple = TargetTriple::create(effective_target);
        let tm = Target::from_triple(&triple)
            .map_err(|e| anyhow!("no LLVM target for `{effective_target}`: {e}"))?
            .create_target_machine(
                &triple,
                &cpu,
                &features,
                OptimizationLevel::None,
                RelocMode::PIC,
                CodeModel::Default,
            )
            .ok_or_else(|| anyhow!("failed to create TargetMachine for `{effective_target}`"))?;
        unsafe extern "C" {
            fn perry_llvm_has_features(
                machine: *mut core::ffi::c_void,
                features: *const core::ffi::c_char,
            ) -> bool;
        }
        let feature = if is_x64 { c"+crc32" } else { c"+crc" };
        // SAFETY: the machine is alive, and LLVM only reads the name.
        Ok(unsafe { perry_llvm_has_features(tm.as_mut_ptr().cast(), feature.as_ptr()) })
    }
}

/// Whether `effective_target`'s thread-locals are emulated: OpenHarmony,
/// where rustc builds the runtime archive with `tls-model = emulated` (its
/// target spec), so the runtime's own thread-locals exist only as
/// `__emutls_v.<name>` control variables. Emitted code that names one of them
/// natively finds no TLS symbol to bind to, and the program's own
/// thread-locals (module state of a program that starts a Worker) take the
/// same model as the runtime it is linked with. Android (API 29,
/// `android_api_level!`) builds its runtime with native thread-locals
/// (`.cargo/config.toml`: `tls-model=global-dynamic`), so it is not emulated.
pub(crate) fn emulated_tls(effective_target: &str) -> bool {
    effective_target.contains("ohos")
}

/// `-O0` picks the instruction selector that compiles fastest: FastISel.
/// It is LLVM's `-O0` default on x86-64; on AArch64 the default is GlobalISel,
/// which takes longer. Set on this machine only, not through the process-wide
/// option parse, so units at other levels keep their selector.
///
/// Only this backend needs it. The external `clang` path carries no such
/// flag: it is taken by platforms without native statepoints, and clang's own
/// `-O0` choice is correct there, only slower on AArch64.
fn select_with_fast_isel(tm: &TargetMachine) {
    use llvm_sys::target_machine::{LLVMSetTargetMachineFastISel, LLVMSetTargetMachineGlobalISel};
    // SAFETY: `tm` owns a live target machine; both calls set a field of it.
    unsafe {
        LLVMSetTargetMachineGlobalISel(tm.as_mut_ptr(), 0);
        LLVMSetTargetMachineFastISel(tm.as_mut_ptr(), 1);
    }
}

pub(super) fn optimize_and_emit(
    module: &inkwell::module::Module<'_>,
    effective_target: &str,
    opt: char,
    mcpu_native: bool,
    explicit_cpu: Option<&str>,
    mllvm: &[String],
    emit_asm: bool,
    sanitizer: Option<crate::native_mode::Sanitizer>,
    scan_roots: bool,
    mut stats: Option<&mut UnitCodegenStats>,
) -> Result<Vec<Vec<u8>>> {
    let verification = if crate::verify_facts::enabled() {
        Some(super::verify_facts_copies::Inventory::capture(module)?)
    } else {
        None
    };
    #[cfg(feature = "target-wasi")]
    crate::wasi_toolchain::check_linked(effective_target)?;
    global_init(mllvm);
    announce();
    // Negative control (`PERRY_CODEGEN_UNIT_SABOTAGE=fail`): every unit fails
    // here, so that a test can read how a failed unit is reported.
    if std::env::var("PERRY_CODEGEN_UNIT_SABOTAGE").as_deref() == Ok("fail") {
        return Err(anyhow!("PERRY_CODEGEN_UNIT_SABOTAGE=fail"));
    }

    // A debug build (`-O0`) is compiled for the time to the first run. It
    // leaves out what changes only the speed or size of the code, and checks
    // the module once, as it goes to the backend: that run rejects what the
    // two before it would, unless a pass in between already failed on it. A
    // compiler built with assertions keeps all three.
    let fast_compile = opt == '0';
    let verify_once = fast_compile && scan_roots && !cfg!(debug_assertions);
    if !verify_once {
        module
            .verify()
            .map_err(|e| anyhow!("LLVM verifier rejected module:\n{}", e.to_string()))?;
    }

    let triple = TargetTriple::create(effective_target);
    let target = Target::from_triple(&triple)
        .map_err(|e| anyhow!("no LLVM target for `{effective_target}`: {e}"))?;
    let (cpu, features) = if effective_target.starts_with("wasm32") {
        // #10073: `return_call` only where proper tail calls are on, so the
        // default build's tail calls stay calls.
        let tail_call = if crate::function::program_proper_tail_calls() {
            ",+tail-call"
        } else {
            ""
        };
        (
            "generic".to_string(),
            format!("+exception-handling{tail_call}"),
        )
    } else {
        cpu_and_features(effective_target, mcpu_native, explicit_cpu)
    };
    let opt_level = match opt {
        '0' => OptimizationLevel::None,
        '1' => OptimizationLevel::Less,
        '2' | 's' | 'z' => OptimizationLevel::Default,
        _ => OptimizationLevel::Aggressive,
    };
    let tm = target
        .create_target_machine(
            &triple,
            &cpu,
            &features,
            opt_level,
            reloc_mode_for(
                effective_target,
                std::env::var("PERRY_WASM_STATIC_RELOC").as_deref() == Ok("1"),
            ),
            CodeModel::Default,
        )
        .ok_or_else(|| anyhow!("failed to create TargetMachine for `{effective_target}`"))?;
    if opt == '0' {
        select_with_fast_isel(&tm);
    }
    #[cfg(feature = "target-wasi")]
    if effective_target.starts_with("wasm32") {
        unsafe extern "C" {
            fn perry_llvm_enable_wasm_eh(machine: *mut core::ffi::c_void);
        }
        unsafe {
            perry_llvm_enable_wasm_eh(tm.as_mut_ptr().cast());
        }
    }
    // One input section per function and per global (`-ffunction-sections
    // -fdata-sections`), so the link drops every one nothing references (DCE
    // layer 0). wasm-ld already links per function and keeps its own data
    // layout.
    if !effective_target.starts_with("wasm32") {
        unsafe extern "C" {
            fn perry_llvm_unique_sections(machine: *mut core::ffi::c_void);
        }
        unsafe {
            perry_llvm_unique_sections(tm.as_mut_ptr().cast());
        }
    }
    if emulated_tls(effective_target) {
        unsafe extern "C" {
            fn perry_llvm_emulated_tls(machine: *mut core::ffi::c_void);
        }
        unsafe {
            perry_llvm_emulated_tls(tm.as_mut_ptr().cast());
        }
    }

    // Same trust order as the subprocess path: `-target` wins over whatever
    // triple the module text states, and the module optimizes under the
    // machine's real datalayout.
    module.set_triple(&triple);
    super::set_data_layout(module, &tm);
    super::coff::coalesce_helpers(module, effective_target);
    // Before the inlining (see `cold_paths`).
    // Branch weights: they move blocks and spills, never what runs.
    if !fast_compile {
        super::cold_paths::apply(module);
    }

    // Scan target: perry's own early pipeline. The inlining of the bodies the
    // front end admitted runs here, in parts, so that the stack checks
    // (`stack_checks`), the tail calls and the inline-chain scopes
    // (`inline_frames`) work on the inlined bodies before LLVM's pipeline.
    let mut inline_chains = String::new();
    // The scopes of a unit that stamped a chain stay until it is emitted:
    // the chain's carrier is the call's location.
    let mut carried_frames = None;
    if scan_roots {
        // Unused pure reads of a home go before the inlining judges sizes.
        module
            .run_passes("function(dce)", &tm, PassBuilderOptions::create())
            .map_err(|e| anyhow!("early dead-code cleanup failed: {e}"))?;
        // Sizes before the inlining: the per-unit report compares them with
        // the census after it.
        let pre_sizes = if stats.is_none() {
            std::collections::HashMap::new()
        } else {
            pre_rewrite_sizes(module)
        };
        if let Some(stats) = stats.as_deref_mut() {
            stats.functions = pre_sizes.len();
            stats.pre_rewrite_instructions = pre_sizes.values().sum();
            stats.pre_rewrite_widest = pre_sizes
                .iter()
                .max_by_key(|(_, n)| **n)
                .map(|(name, n)| (name.clone(), *n));
        }
        let rewrite_started = std::time::Instant::now();
        let early = |passes: &str| {
            module
                .run_passes(passes, &tm, PassBuilderOptions::create())
                .map_err(|e| {
                    anyhow!(
                        "in-process early pass `{passes}` failed:\n{}",
                        e.to_string()
                    )
                })
        };
        // The forwarders inlined first, scopes before the inlining of the
        // bodies, the stack checks after the inlining that duplicates them.
        let scopes = super::inline_frames::inline_forwarders(module, &|| {
            early(crate::linker::EARLY_INLINE_PASS)
        })?;
        let frames =
            super::inline_frames::prepare(module, scopes, super::inline_frames::HOST_EMITS);
        early(crate::linker::EARLY_INLINE_PASS)?;
        if super::stack_checks::prologue_cost_enabled() {
            super::stack_checks::apply(module);
        }
        early(crate::linker::EARLY_CLEANUP_PASSES)?;
        // Before `stamp`: a gc-leaf call records no frame.
        super::tail_calls::apply(
            module,
            super::loop_interrupt::polls_enabled_for(effective_target),
        )?;
        if let Some(frames) = frames.as_ref() {
            inline_chains = super::inline_frames::stamp(
                module,
                frames,
                super::inline_frames::section_applies(effective_target),
            )?;
        }
        // LLVM's inliner, below, names no chain.
        super::inline_frames::keep_physical_frames(module);
        if let Some(frames) = frames {
            if inline_chains.is_empty() {
                super::inline_frames::finish(module, frames);
            } else {
                carried_frames = Some(frames);
            }
        }
        if let Some(stats) = stats.as_deref_mut() {
            stats.rewrite_secs = rewrite_started.elapsed().as_secs_f64();
            let (_, total, widest) = module_instruction_census(module);
            stats.post_rewrite_instructions = total;
            stats.post_rewrite_widest = widest;
        }
    }

    // A debug build optimizes nothing, and `-Oz` asks for the smallest code.
    let hold = !matches!(opt, '0' | 'z');
    if hold {
        super::never_runs::hold(module, &tm)?;
    }
    let opt = if super::loop_speed::applies(opt, effective_target) {
        super::loop_speed::apply(module);
        '2'
    } else {
        opt
    };
    // A sanitizer adds its calls to the code the optimizer leaves, as in clang.
    let watched;
    let pipeline = match sanitizer {
        Some(sanitizer) => {
            watched = format!("{},{}", optimization_pipeline(opt), sanitizer.passes());
            watched.as_str()
        }
        None => optimization_pipeline(opt),
    };
    let optimize_started = std::time::Instant::now();
    if !fast_compile {
        super::early_inline::run(module, &tm)?;
    }
    module
        .run_passes(pipeline, &tm, PassBuilderOptions::create())
        .map_err(|e| anyhow!("pass pipeline `{pipeline}` failed:\n{}", e.to_string()))?;
    if hold {
        super::never_runs::release(module);
    }
    if let Some(stats) = stats.as_deref_mut() {
        stats.optimize_secs = optimize_started.elapsed().as_secs_f64();
    }
    if !fast_compile {
        // Folds a per-shape body into its identical twin; without it both
        // stay, each complete under its own name.
        super::equivalent_shape_bodies::apply(module);
        // After every pass that rewrites branches: the slow arms' weights.
        super::cold_paths::reassert(module);
    }
    if effective_target.starts_with("wasm32") {
        super::tail_calls::return_in_place(module);
    }
    // Behind the optimizer, before the last check of the module.
    if scan_roots && crate::codegen::helpers::linear_memory_stack(effective_target) {
        super::stack_stores::poll_at_entries(module);
        super::owner_words::apply(module);
        super::stack_stores::apply(module);
        super::owner_words::drop_marks(module);
    }
    if scan_roots {
        // The one check of a debug build (`verify_once`), and the last of
        // every other: the module as it goes to the backend.
        module
            .verify()
            .map_err(|e| anyhow!("LLVM verifier rejected the optimized module:\n{e}"))?;
    }
    // #12633: back-edge interrupt polls, placed on the final loops (see
    // `loop_interrupt` for why after the optimizer and not before it).
    if super::loop_interrupt::polls_enabled_for(effective_target) {
        let poll_started = std::time::Instant::now();
        super::loop_interrupt::place(module, &tm)?;
        if std::env::var_os("PERRY_CODEGEN_UNIT_TIMINGS").is_some() {
            eprintln!(
                "[perry] codegen: loop interrupt polls {:.3}s (opt {:.3}s)",
                poll_started.elapsed().as_secs_f64(),
                poll_started.duration_since(optimize_started).as_secs_f64(),
            );
        }
    }
    super::loop_alignment::apply(module, &target);
    // Where LLVM runs its own: on the final loops, last before selection.
    if scan_roots && !fast_compile && !crate::linker::keeps_base_rewrites(effective_target) {
        super::loop_reduce::apply(module, &tm);
    }
    // Behind the last pass that computes an address.
    if scan_roots && !crate::codegen::helpers::linear_memory_stack(effective_target) {
        super::owner_words::apply(module);
    }
    // Include small units as well as budget offenders, so before/after size
    // audits do not lose their subject when a fix brings it below the cap.
    if std::env::var_os("PERRY_CODEGEN_UNIT_TIMINGS").is_some() {
        let (functions, total, widest) = module_instruction_census(module);
        if let Some((name, instructions)) = widest {
            eprintln!(
                "[perry] codegen: `{name}` has {instructions} instructions after IR optimization \
                 (unit total {total}, {functions} functions, opt {:.3}s)",
                optimize_started.elapsed().as_secs_f64(),
            );
        }
    }

    // After every IR-level fold has seen the constants: NaN-box operands of
    // the marked functions become reads of the runtime's table.
    super::nanbox_operands::apply(module, effective_target);
    if let Some(verification) = verification {
        verification.finish(module)?;
        module
            .verify()
            .map_err(|e| anyhow!("verification copy metadata: {e}"))?;
    }

    // Last change to the module before emission, so it sees exactly the
    // functions that become symbols (see `crate::function_order`).
    super::function_layout::apply(
        module,
        &crate::function_order::program_function_layout(),
        effective_target,
    );
    // An object names only what its code and data use. LLVM writes a symbol
    // for every declaration with a visibility, used or not, and only a TLS
    // relocation makes an undefined symbol a TLS symbol: an unused `hidden
    // thread_local` declaration becomes an untyped one, and the linker rejects
    // it against the definition ("TLS definition mismatches non-TLS reference").
    module
        .run_passes("strip-dead-prototypes", &tm, PassBuilderOptions::create())
        .map_err(|e| anyhow!("unused declaration cleanup failed: {e}"))?;

    let kind = if emit_asm {
        FileType::Assembly
    } else {
        FileType::Object
    };
    let emit_started = std::time::Instant::now();
    let emit = |tm: &TargetMachine, m: &inkwell::module::Module<'_>| -> Result<Vec<u8>> {
        tm.write_to_memory_buffer(m, kind)
            .map(copy_emission_bytes)
            .map_err(|e| anyhow!("{kind:?} emission failed:\n{}", e.to_string()))
    };
    // A unit with inline chains writes its inline-frame section in the same
    // emission (`inline_frames::emit`: LLVM's own entry, plus a handler on its
    // printer). Where that section is not written (a Windows host or target,
    // wasm) a body that can record a frame is not inlined at all
    // (`closed_targets::inline_frames_target`): a stack trace loses nothing.
    // `PERRY_INLINE_FRAMES_STDPIPE` (measurement arm): such a unit is emitted
    // as every other unit, with no handler and no section; all else of its
    // object must be the same (`scripts/inline_frames/cmpobj.py`).
    let framed =
        !inline_chains.is_empty() && super::inline_frames::section_applies(effective_target);
    let piece = if framed && std::env::var_os(super::inline_frames::STDPIPE).is_none() {
        super::inline_frames::emit(&tm, module, !emit_asm, &inline_chains)?
    } else if super::inline_frames::own_entry_applies(effective_target) {
        // The same emission without a section. It carries the pass that empties
        // the dead words of a finished walk (`dead_words.cpp`).
        super::inline_frames::emit_with(&tm, module, !emit_asm, None)?
    } else {
        emit(&tm, module)?
    };
    if let Some(dir) = std::env::var_os(KEEP_UNIT_OBJECTS) {
        keep_unit_object(std::path::Path::new(&dir), module, framed, &piece)?;
    }
    if let Some(frames) = carried_frames {
        super::inline_frames::finish(module, frames);
    }
    let pieces = vec![piece];
    if let Some(stats) = stats {
        stats.emit_secs = emit_started.elapsed().as_secs_f64();
    }
    Ok(pieces)
}

/// `PERRY_KEEP_UNIT_OBJECTS=<dir>`: every emitted piece is also written there,
/// as `<module name>.c.o` (a unit with inline chains) or `<module name>.n.o`,
/// so that two compiles of one program can be compared unit by unit.
const KEEP_UNIT_OBJECTS: &str = "PERRY_KEEP_UNIT_OBJECTS";

fn keep_unit_object(
    dir: &std::path::Path,
    module: &inkwell::module::Module<'_>,
    framed: bool,
    piece: &[u8],
) -> Result<()> {
    use std::io::Write;
    let unit: String = module
        .get_name()
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let kind = if framed { 'c' } else { 'n' };
    // Two pieces of one name: the later one gets the next free number.
    for n in 0u32.. {
        let path = dir.join(format!("{unit}.{n}.{kind}.o"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => return Ok(file.write_all(piece)?),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(anyhow!("{KEEP_UNIT_OBJECTS}: {}: {e}", path.display())),
        }
    }
    unreachable!()
}

/// LLVM 23 rejects `default<Os>`/`default<Oz>`: size optimization is `O2`
/// plus the `optsize`/`minsize` function attributes, which
/// `linker::application_size_function_attrs` already writes on every
/// definition the size levels apply to.
///
/// A native `-Os` unit does not come here as `'s'`: it runs `O2` with the
/// attribute deciding per function ([`super::loop_speed`]).
///
/// Every level drops the `available_externally` bodies (another unit's
/// functions, there to be inlined: `module/inline_copies.rs`). The optimizing
/// pipelines contain that pass; `default<O0>` does not.
pub(super) fn optimization_pipeline(opt: char) -> &'static str {
    match opt {
        '0' => "default<O0>,elim-avail-extern",
        '1' => "default<O1>",
        '2' => "default<O2>",
        's' | 'z' => "default<O2>",
        _ => "default<O3>",
    }
}

/// Copy the LLVM payload, excluding its storage terminator. Inkwell 0.9
/// (the Windows dependency) includes that terminator in `as_slice`, whereas
/// 0.10 does not. A trailing NUL is not padding in a Wasm object: it starts an
/// incomplete custom section. The LLVM length also preserves real zero bytes
/// at the end of either an object or emitted assembly.
fn copy_emission_bytes(buffer: inkwell::memory_buffer::MemoryBuffer<'_>) -> Vec<u8> {
    // The owning buffer stays live throughout the query and copy.
    let size = unsafe { llvm_sys::core::LLVMGetBufferSize(buffer.as_mut_ptr()) };
    buffer.as_slice()[..size].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every level the clang-style plan can carry names a pipeline the linked
    /// LLVM accepts. LLVM 23 rejects `default<Os>`/`default<Oz>` with a fatal
    /// error rather than an `Err`, so a wrong mapping aborts this test.
    #[test]
    fn every_opt_level_names_a_pipeline_the_linked_llvm_accepts() {
        let ir = "define i32 @f(i32 %x) optsize minsize {\nentry:\n  ret i32 %x\n}\n";
        for level in ["-O0", "-O1", "-O2", "-O3", "-Os", "-Oz"] {
            crate::inprocess::compile_ll_to_object_inprocess(
                ir,
                "aarch64-apple-darwin",
                &[level.to_string()],
                "opt_level_probe",
                false,
            )
            .unwrap_or_else(|e| panic!("{level}: {e}"));
        }
        assert_eq!(optimization_pipeline('s'), "default<O2>");
    }

    /// A thread-local the module names, emitted for `triple` (assembly).
    fn tls_access_asm(triple: &str) -> String {
        let ir = r#"
@PERRY_AGENT_PTRS = external thread_local global [8 x ptr]
@module_state = thread_local global i64 0

define ptr @agent_slot() {
entry:
  %p = getelementptr inbounds [8 x ptr], ptr @PERRY_AGENT_PTRS, i64 0, i64 2
  %v = load ptr, ptr %p
  ret ptr %v
}

define i64 @state() {
entry:
  %v = load i64, ptr @module_state
  ret i64 %v
}
"#;
        let asm = crate::inprocess::single_piece(
            crate::inprocess::compile_ll_to_object_inprocess(
                ir,
                triple,
                &["-O2".to_string(), "-S".to_string()],
                "tls_model_probe",
                false,
            )
            .expect("emit"),
        );
        String::from_utf8(asm).expect("utf-8 assembly")
    }

    /// OpenHarmony thread-locals take the model rustc builds its runtime
    /// archive with (`tls-model = emulated`): every access goes through
    /// `__emutls_get_address` on the `__emutls_v.<name>` control variable the
    /// runtime defines, and no native TLS relocation is left for a `-shared`
    /// link to reject. Linux and Android (API 29, runtime built with
    /// `tls-model=global-dynamic`) keep native TLS.
    #[test]
    fn emulated_tls_matches_the_runtime_archive_model() {
        for triple in ["aarch64-unknown-linux-ohos", "x86_64-unknown-linux-ohos"] {
            assert!(emulated_tls(triple), "{triple}");
            let asm = tls_access_asm(triple);
            assert!(asm.contains("__emutls_get_address"), "{triple}:\n{asm}");
            assert!(
                asm.contains("__emutls_v.PERRY_AGENT_PTRS"),
                "{triple}:\n{asm}"
            );
            assert!(asm.contains("__emutls_v.module_state"), "{triple}:\n{asm}");
            for native in ["tprel", "tpoff", "tlsdesc", "tlsgd", "gottprel"] {
                assert!(
                    !asm.to_ascii_lowercase().contains(native),
                    "{triple}: native TLS `{native}` left:\n{asm}"
                );
            }
        }
        for triple in [
            "x86_64-unknown-linux-gnu",
            "aarch64-unknown-linux-gnu",
            "aarch64-unknown-linux-android29",
            "x86_64-unknown-linux-android29",
        ] {
            assert!(!emulated_tls(triple), "{triple}");
            let asm = tls_access_asm(triple);
            assert!(!asm.contains("__emutls"), "{triple}:\n{asm}");
        }
    }

    #[test]
    fn static_reloc_is_opt_in_and_wasm32_only() {
        for wasm in ["wasm32-wasip1", "wasm32-wasip2"] {
            assert_eq!(reloc_mode_for(wasm, true), RelocMode::Static);
            assert_eq!(reloc_mode_for(wasm, false), RelocMode::PIC);
        }
        for native in ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"] {
            assert_eq!(reloc_mode_for(native, true), RelocMode::PIC);
            assert_eq!(reloc_mode_for(native, false), RelocMode::PIC);
        }
    }

    #[test]
    fn emission_copy_excludes_storage_terminator_but_preserves_payload_zeros() {
        for payload in [&[][..], &[1, 2, 3][..], &[0, 1, 0, 0][..]] {
            // Construct through LLVM, as target-machine emission does. The
            // two Inkwell versions also differ in their input-copy API.
            let buffer = unsafe {
                inkwell::memory_buffer::MemoryBuffer::new(
                    llvm_sys::core::LLVMCreateMemoryBufferWithMemoryRangeCopy(
                        payload.as_ptr().cast(),
                        payload.len(),
                        c"binary-emission".as_ptr(),
                    ),
                )
            };
            assert_eq!(copy_emission_bytes(buffer), payload);
        }
    }

    /// The initialized backend set must cover every triple the compile driver
    /// can produce. `initialize_all()` cost +86.9 MB of static link for ~18
    /// unreachable backends; this pins the replacement, so narrowing it
    /// further — or adding a target without initializing its backend — fails
    /// here rather than at a user's compile.
    #[test]
    fn every_supported_triple_resolves_to_an_initialized_backend() {
        global_init(&[]);
        for triple in [
            "arm64-apple-macosx",
            "aarch64-apple-ios",
            "aarch64-apple-watchos",
            "arm64_32-apple-watchos",
            "aarch64-unknown-linux-gnu",
            "aarch64-unknown-linux-musl",
            "aarch64-linux-android",
            "x86_64-apple-darwin",
            "x86_64-unknown-linux-gnu",
            "x86_64-pc-windows-msvc",
            "i686-unknown-linux-gnu",
        ] {
            let t = TargetTriple::create(triple);
            assert!(
                Target::from_triple(&t).is_ok(),
                "{triple} has no initialized LLVM backend — the compile driver \
                 can emit this triple, so `global_init` must initialize it"
            );
        }
    }

    /// #7327 CI regression: an empty CPU string makes LLVM pick `generic`,
    /// which on aarch64 is ARMv8.0 and has no FEAT_JSCVT — so the
    /// `llvm.aarch64.fjcvtzs` that codegen emits for any Apple arm64 triple
    /// cannot be selected and the compile aborts. Clang defaults that triple to
    /// `apple-m1`, which is the assumption `set_jscvt_for_target` already makes.
    /// Reproduced with `PERRY_TARGET_CPU=generic`, which is the path CI took.
    #[test]
    fn apple_aarch64_defaults_to_a_cpu_with_feat_jscvt() {
        for triple in [
            "arm64-apple-macosx",
            "arm64-apple-darwin",
            "aarch64-apple-darwin",
            "arm64-apple-ios",
        ] {
            assert_eq!(
                default_cpu_for_triple(triple),
                "apple-m1",
                "{triple} must not fall back to LLVM's ARMv8.0 `generic`: codegen \
                 emits llvm.aarch64.fjcvtzs for Apple arm64 triples"
            );
        }
        // Everything else keeps LLVM's portable baseline, matching the clang
        // path when no tuning flag is passed.
        for triple in [
            "x86_64-apple-darwin",
            "aarch64-unknown-linux-gnu",
            "x86_64-unknown-linux-gnu",
        ] {
            assert_eq!(default_cpu_for_triple(triple), "", "{triple}");
        }
    }

    /// `-S` must not be swallowed by the catch-all that ignores `-c`: the statepoint backends
    /// would ask for assembly and be handed an object, and the failure would surface two
    /// steps later as `ld: unknown file type`, because #7314's compact-map rewriter rewrites
    /// `.llvm_stackmaps` in assembly *text* and would have nothing to rewrite.
    #[test]
    fn dash_s_requests_assembly_and_dash_c_does_not() {
        let (_, _, _, _, emit_asm, _) =
            interpret_plan_args(&["-O2".into(), "-S".into()]).expect("args parse");
        assert!(emit_asm, "-S must request assembly");

        let (_, _, _, _, emit_asm, _) =
            interpret_plan_args(&["-O2".into(), "-c".into()]).expect("args parse");
        assert!(!emit_asm, "-c must still request an object");
    }

    /// `-fsanitize=` is read, not dropped: the passes of that sanitizer are what
    /// puts its calls into the object.
    #[test]
    fn a_sanitizer_is_read_from_the_plan() {
        use crate::native_mode::Sanitizer;
        let read = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
            interpret_plan_args(&args).map(|(.., sanitizer)| sanitizer)
        };
        assert_eq!(read(&["-O3", "-c"]).expect("args parse"), None);
        for sanitizer in Sanitizer::ALL {
            let flag = sanitizer.clang_flag();
            assert_eq!(
                read(&["-O3", "-c", &flag]).expect("args parse"),
                Some(sanitizer)
            );
        }
        assert!(read(&["-O3", "-fsanitize=memory"]).is_err());
    }

    /// The property the wiring depends on: the same module emitted with
    /// `FileType::Assembly` is assembler text carrying a stack-map section,
    /// not an object. If this ever silently produced an object again, the
    /// compact-map rewrite would find no `.llvm_stackmaps` to shrink and the
    /// GC would be reading an empty map — the #7332 shape, a binary that
    /// looks correct until a collection frees something live.
    #[test]
    fn assembly_emission_is_text_not_an_object() {
        let context = Context::create();
        let ir = r#"
define i32 @f(i32 %x) {
entry:
  %y = add i32 %x, 1
  ret i32 %y
}
"#;
        let module = parse_ir_text(&context, ir, "asm_probe").expect("probe parses");
        global_init(&[]);
        let triple = TargetMachine::get_default_triple();
        let target = Target::from_triple(&triple).expect("host target");
        let tm = target
            .create_target_machine(
                &triple,
                "",
                "",
                OptimizationLevel::None,
                RelocMode::PIC,
                CodeModel::Default,
            )
            .expect("target machine");

        let asm = tm
            .write_to_memory_buffer(&module, FileType::Assembly)
            .expect("assembly emission");
        let text = String::from_utf8_lossy(asm.as_slice()).to_string();
        assert!(
            text.contains(".globl") || text.contains(".global"),
            "expected assembler directives, got:\n{}",
            &text[..text.len().min(200)]
        );

        let obj = tm
            .write_to_memory_buffer(&module, FileType::Object)
            .expect("object emission");
        assert_ne!(
            asm.as_slice(),
            obj.as_slice(),
            "assembly and object emission returned identical bytes — `-S` is \
             being ignored somewhere in the emission path"
        );
    }

    /// A unit that only carries another unit's body for inlining does not name
    /// what that body uses. LLVM writes a symbol for a hidden declaration even
    /// when nothing uses it, and without a relocation that symbol is not TLS, so
    /// `ld -r` rejected the units of a split module with a Worker.
    #[test]
    fn a_dropped_inline_copy_leaves_no_symbol_behind() {
        use object::{Object, ObjectSymbol};
        const COPY: &str = r#"
@slot = external hidden thread_local global i64
@used_slot = external hidden thread_local global i64
declare void @sink(ptr)
define available_externally void @copied() {
entry:
  call void @sink(ptr @slot)
  ret void
}
define void @caller() {
entry:
  call void @copied() noinline
  call void @sink(ptr @used_slot)
  ret void
}
"#;
        // Unused from the start: whatever pass leaves it so.
        const UNUSED: &str = r#"
@slot = external hidden thread_local global i64
@used_slot = external hidden thread_local global i64
define ptr @caller() {
entry:
  ret ptr @used_slot
}
"#;
        for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
            for (what, ir) in [("copy", COPY), ("unused", UNUSED)] {
                for level in ["-O0", "-O2"] {
                    let context = inkwell::context::Context::create();
                    let module = crate::inprocess::parse_ir_text(&context, ir, "inline_copy")
                        .expect("the unit parses");
                    let args = [level.to_string(), "-c".to_string()];
                    let object = crate::inprocess::single_piece(
                        crate::inprocess::optimize_and_emit_module(&module, target, &args, true)
                            .expect("the unit emits"),
                    );
                    let file = object::File::parse(&*object).expect("an ELF object");
                    let kind = |name: &str| {
                        file.symbols()
                            .find(|s| s.name() == Ok(name))
                            .map(|s| s.kind())
                    };
                    assert_eq!(kind("slot"), None, "{target} {level} {what}");
                    assert_eq!(
                        kind("used_slot"),
                        Some(object::SymbolKind::Tls),
                        "{target} {level} {what}"
                    );
                }
            }
        }
    }
}
