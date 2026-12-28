//! Automatic specialization for a strictly proven whole-program subset.
//! This does not use the runtime-feature detector as an effects proof.
mod analysis;
mod emit;

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

use super::{CompilationContext, CompileArgs, CompileResult, JavaScriptPlatform};
use crate::OutputFormat;

/// What turns the proven program into an executable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    /// The host C compiler, with `output.c` writing to possibly asynchronous
    /// descriptors.
    HostC,
    /// `wasm-ld` alone: the module calls the host's `fd_write` itself.
    #[cfg(feature = "target-wasi")]
    WasiP1,
}

/// `web_page`: the module is one file of a `--target web` directory, whose
/// driver reports the result.
pub(super) fn try_compile(
    args: &CompileArgs,
    ctx: &CompilationContext,
    web_page: bool,
    format: OutputFormat,
    verbose: u8,
) -> Result<Option<CompileResult>> {
    let backend = match build_eligibility(args, ctx, |name| std::env::var_os(name).is_some()) {
        Ok(backend) => backend,
        Err(reason) => {
            explain_fallback(reason, format, verbose);
            return Ok(None);
        }
    };
    // Reparse the ORIGINAL source, never HIR or a folded/reachable-only body.
    // Normal collection/preflight has already validated configuration and the
    // graph. A full syntax allowlist prevents dead functions/imports/effects
    // from disappearing before this proof can see them.
    let source = fs::read_to_string(&args.input)?;
    let proof = match analysis::analyze(&source, &args.input.to_string_lossy()) {
        Ok(proof) => proof,
        Err(reason) => {
            explain_fallback(reason, format, verbose);
            return Ok(None);
        }
    };
    let reach_report = super::reach_report::start(ctx, false)?;
    let ir = match backend {
        Backend::HostC => emit::llvm_ir(&proof),
        #[cfg(feature = "target-wasi")]
        Backend::WasiP1 => emit::wasi_ir(&proof),
    };
    if let Some(report) = &reach_report {
        report.census.capture_tiny_ir(&ir)?;
        report.check()?;
    }
    let triple = args
        .target
        .as_deref()
        .and_then(perry_codegen::resolve_target_triple);
    let object = perry_codegen::linker::compile_ll_to_object(&ir, triple.as_deref())
        .context("compiling proven tiny-program entry")?;
    let staging = tempfile::tempdir().context("staging tiny-program object")?;
    let object_path = staging.path().join("tiny.o");
    fs::write(&object_path, object)?;
    let stem = args
        .input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    let output = args.output.clone().unwrap_or_else(|| {
        super::output_path::default_output_path(false, false, args.target.as_deref(), stem)
    });
    // Use an absolute output argument so a user filename beginning with '-'
    // cannot be interpreted as a linker option.
    let absolute_output = if output.is_absolute() {
        output.clone()
    } else {
        std::env::current_dir()?.join(&output)
    };
    let helper_path = staging.path().join("tiny-output.o");
    super::run_lock_verify_for_compile(ctx, args.target.as_deref())?;
    let announce = verbose > 0 && matches!(format, OutputFormat::Text);
    if announce {
        println!(
            "  using proven tiny program: {} constant output calls; no managed runtime",
            proof.outputs().len()
        );
    }
    let has_helper = backend == Backend::HostC && !proof.outputs().is_empty();
    match backend {
        Backend::HostC => link_host(
            args,
            has_helper,
            &helper_path,
            &object_path,
            &absolute_output,
            announce,
        )?,
        #[cfg(feature = "target-wasi")]
        Backend::WasiP1 => super::link::wasi::link_tiny(&object_path, &absolute_output, verbose)?,
    }
    if args.keep_intermediates {
        fs::copy(&object_path, output.with_extension("tiny.o"))?;
        fs::write(output.with_extension("tiny.ll"), &ir)?;
        if has_helper {
            fs::copy(&helper_path, output.with_extension("tiny-output.o"))?;
            fs::write(
                output.with_extension("tiny-output.c"),
                include_str!("output.c"),
            )?;
        }
    }
    if let Some(report) = &reach_report {
        report.finish(&output)?;
    }
    if let Err(e) = super::source_need::tiny(&output) {
        eprintln!("[source-need] warning: {e:#}");
    }
    // `wasm-ld` strips; the host's `strip` does not read a module.
    if backend == Backend::HostC {
        super::post_link::strip_final_binary(
            ctx,
            &output,
            args.target.as_deref(),
            false,
            false,
            false,
            false,
            false,
            false,
        )?;
    }
    if matches!(format, OutputFormat::Text) {
        println!("Wrote executable: {}", output.display());
    }
    super::post_link::print_binary_size(format, &output);
    super::size_report::emit_size_report(format, &output, args.report_size);
    if matches!(format, OutputFormat::Json) && !web_page {
        println!(
            "{}",
            serde_json::json!({
                "success": true,
                "output": output,
                "native_modules": ctx.native_modules.len(),
                "js_modules": ctx.js_modules.len(),
                "build_cache": {"hit": false, "miss_reason": "tiny program specialization"},
                "codegen_cache": null,
                "link_cache": {
                    "linked": 1, "skipped": 0, "object_fingerprints_used": 0,
                    "object_files_hashed": 0, "external_inputs_hashed": 0,
                },
                "runtimeProfile": "tiny",
                "outputCalls": proof.outputs().len(),
            })
        );
    }
    Ok(Some(CompileResult {
        output_path: output,
        target: args.target.clone().unwrap_or_else(|| "native".to_string()),
        bundle_id: None,
        is_dylib: false,
        codegen_cache_stats: None,
    }))
}

fn link_host(
    args: &CompileArgs,
    has_output: bool,
    helper_path: &Path,
    object_path: &Path,
    absolute_output: &Path,
    announce: bool,
) -> Result<()> {
    // The host C compiler supplies the platform's stat/poll/errno ABI. This
    // source is embedded in the compiler, so an npm install needs no checkout.
    if has_output {
        let helper_source = helper_path.with_extension("c");
        fs::write(&helper_source, include_str!("output.c"))?;
        let mut cc = Command::new("cc");
        if cfg!(target_os = "macos") {
            cc.args([
                "-arch",
                if cfg!(target_arch = "aarch64") {
                    "arm64"
                } else {
                    "x86_64"
                },
            ]);
        }
        cc.args(["-std=c11", "-O2", "-c"])
            .arg(&helper_source)
            .arg("-o")
            .arg(helper_path);
        if args.target.as_deref() == Some("macos") {
            cc.arg("-mmacosx-version-min=15.0");
        }
        let built = cc
            .output()
            .context("compiling tiny console output helper")?;
        if !built.status.success() {
            bail!(
                "tiny output helper failed: {}",
                String::from_utf8_lossy(&built.stderr)
            );
        }
    }
    let mut command = Command::new("cc");
    if cfg!(target_os = "macos") {
        command.args([
            "-arch",
            if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "x86_64"
            },
        ]);
    }
    if has_output {
        command.arg(helper_path);
    }
    if args.target.as_deref() == Some("macos") {
        command.arg("-mmacosx-version-min=15.0");
    }
    command.arg(object_path);
    command.args(super::link::link_pad_args());
    command.arg("-o").arg(absolute_output);
    if cfg!(target_os = "macos") {
        command.arg("-Wl,-dead_strip");
    } else {
        command.arg("-Wl,--gc-sections");
    }
    command.args(super::link::extra_link_args());
    if announce {
        println!("  tiny link: {command:?}");
    }
    let linked = command
        .output()
        .context("linking tiny program with the host C toolchain")?;
    if !linked.status.success() {
        bail!(
            "tiny-program link failed:\n{}{}",
            String::from_utf8_lossy(&linked.stdout),
            String::from_utf8_lossy(&linked.stderr)
        );
    }
    Ok(())
}

fn explain_fallback(reason: &str, format: OutputFormat, verbose: u8) {
    if verbose > 0 && matches!(format, OutputFormat::Text) {
        println!("  tiny program fallback: {reason}");
    }
}

fn build_eligibility(
    args: &CompileArgs,
    ctx: &CompilationContext,
    has_env: impl Fn(&str) -> bool,
) -> Result<Backend, &'static str> {
    let native_target = args.target.as_deref().is_none_or(|target| {
        target == "native"
            || (cfg!(all(target_os = "macos", target_arch = "aarch64")) && target == "macos")
            || (cfg!(all(target_os = "linux", target_arch = "x86_64")) && target == "linux")
            || (cfg!(all(target_os = "linux", target_arch = "aarch64"))
                && target == "linux-aarch64")
    });
    let native_host = cfg!(all(
        target_pointer_width = "64",
        any(target_arch = "x86_64", target_arch = "aarch64"),
        any(target_os = "macos", target_os = "linux")
    ));
    let backend = match args.target.as_deref() {
        // The module is the same on every compiler host.
        #[cfg(feature = "target-wasi")]
        Some("wasip1") => Some(Backend::WasiP1),
        _ => (native_host && native_target).then_some(Backend::HostC),
    };
    let Some(backend) = backend else {
        return Err("requires a native Linux/macOS or WASI preview 1 target");
    };
    if args.libc.is_some()
        || args.output_type != "executable"
        || args.platform != JavaScriptPlatform::Node
    {
        return Err("requires a standalone Node-compatible executable");
    }
    // Honor the existing general optimization opt-out; there is no new flag
    // or environment switch to enable this specialization.
    if args.no_auto_optimize || has_env("PERRY_NO_AUTO_OPTIMIZE") {
        return Err("automatic optimization disabled");
    }
    if args.no_link
        || args.type_check
        || args.print_hir
        || args.trace.is_some()
        || args.focus.is_some()
        || args.debug_symbols
        || args.native_debug
        || args.native_sanitize.is_some()
        || args.opt_report.is_some()
        || args.emit_types.is_some()
        || args.statepoint_report.is_some()
        || args.explain_lowering
        || args.verify_native_regions
        || args.typed_feedback_profile.is_some()
        || args.typed_feedback_sites.is_some()
    {
        return Err("requested build diagnostics require the normal pipeline");
    }
    if args.enable_wasm_runtime
        || args.bundle_extensions.is_some()
        || args.app_bundle_id.is_some()
        || !args.embed.is_empty()
        || !args.asset_module.is_empty()
        || !args.module_alias.is_empty()
        || args.bunfs_root.is_some()
        || args.features.is_some()
        || args.minimal_stdlib
        || args.record_function_order
        || args.function_order.is_some()
        || args.enable_geisterhand
        || args.geisterhand_port.is_some()
        || ctx.needs_ui
        || ctx.needs_plugins
        || ctx.needs_geisterhand
        || ctx.needs_wasm_runtime
        || ctx.precompile_capture
        || !ctx.native_libraries.is_empty()
        || !ctx.embedded_assets.is_empty()
        || !ctx.define.is_empty()
        || ctx.emit_attest
        || ctx.emit_sandbox
        || ctx.lockdown
    {
        return Err("host features or source transforms require the normal pipeline");
    }
    if ctx.native_modules.len() != 1
        || !ctx.js_modules.is_empty()
        || !ctx.native_module_imports.is_empty()
        || !ctx.native_addons.is_empty()
        || ctx.needs_thread
        || ctx.uses_diagnostics
        || ctx.global_object_escapes
        || !ctx.reached_by_run_time_key.is_empty()
    {
        return Err("program is not a standalone effect-free source graph");
    }
    // These existing compiler diagnostics require ordinary generated helpers.
    // Merely retaining symbols (PERRY_KEEP_SYMBOLS) is safe and remains useful
    // for checking that the specialized link truly omits the runtime.
    for name in [
        "PERRY_DEBUG_SYMBOLS",
        "PERRY_OPT_REPORT",
        "PERRY_SAVE_LL",
        "PERRY_LLVM_KEEP_IR",
        "PERRY_NATIVEINST_DIAG",
        "PERRY_SEGVIEW_DIAG",
        "PERRY_OUTLINE_ENTRY_REPORT",
    ] {
        if has_env(name) {
            return Err("compiler instrumentation requires the normal pipeline");
        }
    }
    Ok(backend)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct TestCli {
        #[command(flatten)]
        args: CompileArgs,
    }

    fn defaults() -> (CompileArgs, CompilationContext) {
        let args = TestCli::parse_from(["perry", "app.ts"]).args;
        let mut ctx = CompilationContext::new(".".into());
        ctx.native_modules
            .insert("app.ts".into(), perry_hir::Module::new("app"));
        (args, ctx)
    }

    #[test]
    #[cfg(all(
        any(target_os = "linux", target_os = "macos"),
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    fn ordinary_native_build_needs_no_enabling_switch() {
        let (mut args, ctx) = defaults();
        assert!(build_eligibility(&args, &ctx, |_| false).is_ok());
        // Reporting must preserve this backend's emitted code.
        assert!(build_eligibility(&args, &ctx, |name| name == "PERRY_REACH_REPORT").is_ok());
        args.keep_intermediates = true;
        args.report_size = true;
        assert!(build_eligibility(&args, &ctx, |name| name == "PERRY_KEEP_SYMBOLS").is_ok());
        // Extra link inputs reach the tiny link like every other final link;
        // they must not switch the program to the normal pipeline.
        assert!(build_eligibility(&args, &ctx, |name| name == "PERRY_EXTRA_LINK_ARGS").is_ok());
    }

    #[test]
    #[cfg(feature = "target-wasi")]
    fn a_preview_1_module_is_tiny_on_every_host_and_a_component_is_not() {
        let (mut args, ctx) = defaults();
        args.target = Some("wasip1".into());
        assert_eq!(
            build_eligibility(&args, &ctx, |_| false),
            Ok(Backend::WasiP1)
        );
        assert!(build_eligibility(&args, &ctx, |name| name == "PERRY_NO_AUTO_OPTIMIZE").is_err());
        args.target = Some("wasi".into());
        assert!(build_eligibility(&args, &ctx, |_| false).is_err());
    }

    #[test]
    fn unsupported_build_requests_keep_the_normal_pipeline() {
        for change in [
            |a: &mut CompileArgs| a.target = Some("windows".into()),
            |a: &mut CompileArgs| a.libc = Some("musl".into()),
            |a: &mut CompileArgs| a.output_type = "dylib".into(),
            |a: &mut CompileArgs| a.platform = JavaScriptPlatform::Bun,
            |a: &mut CompileArgs| a.no_auto_optimize = true,
            |a: &mut CompileArgs| a.no_link = true,
            |a: &mut CompileArgs| a.type_check = true,
            |a: &mut CompileArgs| a.print_hir = true,
            |a: &mut CompileArgs| a.debug_symbols = true,
            |a: &mut CompileArgs| a.native_debug = true,
            |a: &mut CompileArgs| a.native_sanitize = Some("thread".into()),
            |a: &mut CompileArgs| a.trace = Some("llvm".into()),
            |a: &mut CompileArgs| a.focus = Some("main".into()),
            |a: &mut CompileArgs| a.explain_lowering = true,
            |a: &mut CompileArgs| a.verify_native_regions = true,
            |a: &mut CompileArgs| a.enable_wasm_runtime = true,
            |a: &mut CompileArgs| a.bundle_extensions = Some("ext".into()),
            |a: &mut CompileArgs| a.app_bundle_id = Some("app".into()),
            |a: &mut CompileArgs| a.embed.push("asset".into()),
            |a: &mut CompileArgs| a.asset_module.push("asset".into()),
            |a: &mut CompileArgs| a.module_alias.push("alias=file.ts".into()),
            |a: &mut CompileArgs| a.features = Some("full".into()),
            |a: &mut CompileArgs| a.minimal_stdlib = true,
            |a: &mut CompileArgs| a.enable_geisterhand = true,
        ] {
            let (mut args, ctx) = defaults();
            change(&mut args);
            assert!(build_eligibility(&args, &ctx, |_| false).is_err());
        }
        let (args, ctx) = defaults();
        for env in [
            "PERRY_NO_AUTO_OPTIMIZE",
            "PERRY_DEBUG_SYMBOLS",
            "PERRY_SAVE_LL",
            "PERRY_OPT_REPORT",
        ] {
            assert!(
                build_eligibility(&args, &ctx, |name| name == env).is_err(),
                "{env}"
            );
        }
    }

    #[test]
    fn host_callbacks_plugins_and_graph_extensions_cannot_bypass_the_proof() {
        for change in [
            |c: &mut CompilationContext| c.needs_ui = true,
            |c: &mut CompilationContext| c.needs_plugins = true,
            |c: &mut CompilationContext| c.needs_geisterhand = true,
            |c: &mut CompilationContext| c.needs_wasm_runtime = true,
            |c: &mut CompilationContext| c.needs_thread = true,
            |c: &mut CompilationContext| c.uses_diagnostics = true,
            |c: &mut CompilationContext| c.precompile_capture = true,
            |c: &mut CompilationContext| c.emit_attest = true,
            |c: &mut CompilationContext| c.emit_sandbox = true,
            |c: &mut CompilationContext| c.lockdown = true,
            |c: &mut CompilationContext| {
                c.native_module_imports.insert("bun:ffi".into());
            },
            |c: &mut CompilationContext| {
                c.native_modules
                    .insert("extra.ts".into(), perry_hir::Module::new("extra"));
            },
        ] {
            let (args, mut ctx) = defaults();
            change(&mut ctx);
            assert!(build_eligibility(&args, &ctx, |_| false).is_err());
        }
    }
}
