//! `--target wasi` link (#11379): the program's wasm32 objects plus the
//! runtime built for `wasm32-wasip2`, linked by wasi-sdk into a WASI 0.2
//! component. The pinned SDK emits WASI 0.2.12 imports; the host must provide
//! those interfaces and Wasm EH (tested with Wasmtime 48).
//!
//! `--target wasi --wasi-preview 1` is the same pipeline for a WASI preview1 core module
//! (runtime built for `wasm32-wasip1`): it imports only
//! `wasi_snapshot_preview1`, carries no component-model adapter and so has no
//! `cabi_realloc`, and is not wrapped into a component. It runs `wasm-ld`
//! itself instead of the clang driver: the runtime archive bundles wasi-libc
//! (`scripts/wasi/wasi_build_runtime.py`), so the link needs no wasi-sdk.
//!
//! Both runtime archives also carry perry-stdlib and the Node module crates
//! (`perry-runtime-static`'s `wasi-node-modules`); the linker keeps only what
//! the program reaches.
//!
//! Deliberately separate from the native link path: no auto-optimize runtime
//! rebuild, no link cache. Only compiled with the off-by-default `target-wasi`
//! feature.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};

use super::super::wasi_flavour::Flavour;

#[path = "wasi_addon.rs"]
mod addon;

/// The objects and sysroot archives that link the program's approved
/// Node-API addons into it (none without addons).
pub(crate) fn addon_link_inputs(
    flavour: Flavour,
    ctx: &super::super::CompilationContext,
    directory: &Path,
    verbose: u8,
) -> Result<Vec<PathBuf>> {
    if ctx.native_addons.is_empty() {
        return Ok(Vec::new());
    }
    addon::addon_link_inputs(flavour, ctx, &wasi_sdk(flavour)?, directory, verbose)
}

/// Linear-memory stack size. Perry's shadow stack and deep recursion need
/// more than wasi-libc's 64 KiB default; placing the stack first also keeps
/// every heap address above the runtime's small-handle band.
const STACK_SIZE: u32 = 8 * 1024 * 1024;

fn sdk_clang(root: &Path) -> PathBuf {
    root.join("bin")
        .join(if cfg!(windows) { "clang.exe" } else { "clang" })
}

/// Where wasi-sdk lives: `$WASI_SDK_PATH`, else its conventional prefix.
fn sdk_root() -> PathBuf {
    std::env::var_os("WASI_SDK_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/opt/wasi-sdk"))
}

fn find_wasi_sdk() -> Option<PathBuf> {
    let root = sdk_root();
    (sdk_clang(&root).is_file() && root.join("share/wasi-sysroot").is_dir()).then_some(root)
}

fn wasi_sdk(flavour: Flavour) -> Result<PathBuf> {
    if let Some(root) = find_wasi_sdk() {
        return Ok(root);
    }
    let root = sdk_root();
    bail!(
        "--target {} links with wasi-sdk, which was not found at {} \
         (set WASI_SDK_PATH to its install directory; releases: \
         https://github.com/WebAssembly/wasi-sdk/releases)",
        flavour.target(),
        root.display()
    )
}

/// What `--target web-runtime` asks of a Preview 1 link; all off otherwise.
#[derive(Clone, Copy, Default)]
pub(crate) struct WebRuntime {
    /// `perry-host.js` runs the module and sets its initial directory.
    pub(crate) host: bool,
    /// The host drives the event loop one turn at a time.
    pub(crate) event_loop: bool,
    /// The program draws through the DOM imports.
    pub(crate) dom: bool,
    /// The program calls a `declare function` the host implements.
    pub(crate) ffi: bool,
}

/// Optional host imports and exports for Preview 1. P2 ignores them.
#[derive(Clone, Copy, Default)]
pub(super) struct HostBindings {
    /// `--target web-runtime`: `perry-host.js` sets the initial directory.
    web: bool,
    web_loop: bool,
    /// `PERRY_WASM_NET=1`: the `perry_net` functions.
    pub(super) net: bool,
    /// `PERRY_WASM_DISCARD=1`: `perry_host.discard_pages`.
    pub(super) discard: bool,
}

impl HostBindings {
    fn for_link(web: WebRuntime) -> Self {
        let on = |name: &str| std::env::var(name).as_deref() == Ok("1");
        Self {
            web: web.host,
            web_loop: web.event_loop,
            net: on("PERRY_WASM_NET"),
            discard: on("PERRY_WASM_DISCARD"),
        }
    }
}

/// The arguments for one link, split out for testing: clang driver arguments
/// for P2, `wasm-ld` arguments for P1. A P2 link always has `sdk`; a P1 link
/// takes `crt1-command.o` and `libc.a` from it when there is one, which a
/// runtime archive that bundles them resolves to nothing.
pub(super) fn link_args(
    flavour: Flavour,
    sdk: Option<&Path>,
    objects: &[PathBuf],
    runtime: &Path,
    output: &Path,
    keep_symbols: bool,
    host: HostBindings,
) -> Vec<String> {
    let mut flags: Vec<Vec<String>> = Vec::new();
    let mut flag = |tokens: &[&str]| flags.push(tokens.iter().map(|t| t.to_string()).collect());
    if !keep_symbols {
        // Compression changes instruction offsets and cannot preserve DWARF.
        flag(&["--strip-all"]);
        flag(&["--compress-relocations"]);
    }
    if flavour == Flavour::P2 {
        // The component adapter allocates through the module's allocator.
        flag(&["--export=cabi_realloc"]);
    }
    if host.web && flavour == Flavour::P1 {
        flag(&["--export=chdir"]);
        flag(&["--export=malloc"]);
    }
    if host.web_loop && flavour == Flavour::P1 {
        flag(&["--export=js_set_event_loop_host_driven"]);
        flag(&["--export=js_event_loop_host_driven"]);
        flag(&["--export=perry_web_loop_turn"]);
    }
    if host.net && flavour == Flavour::P1 {
        // Load the runtime archive member that imports the `perry_net` host
        // functions (outbound TCP and name resolution). Without it the module
        // imports only `wasi_snapshot_preview1`. WASIp2 has sockets of its own.
        flag(&["-u", "perry_net_host"]);
    }
    if host.discard && flavour == Flavour::P1 {
        // Load the member that imports `perry_host.discard_pages`, which the
        // runtime calls to give freed pages back to the host. The WASIp2
        // archive has no such code.
        flag(&["-u", "perry_wasm_discard_host"]);
    }
    flag(&["--stack-first"]);
    flag(&["-z", &format!("stack-size={STACK_SIZE}")]);
    // wasm-ld only warns on a call whose type differs from its callee's
    // and links a stub that traps when reached. That is always a
    // codegen/runtime ABI bug; refuse to produce such a module.
    flag(&["--fatal-warnings"]);

    let sysroot = sdk.map(|sdk| sdk.join("share/wasi-sysroot"));
    let libc = sysroot
        .as_ref()
        .map(|root| root.join("lib").join(flavour.triple()));
    let mut args = Vec::new();
    match flavour {
        Flavour::P2 => {
            args.push(format!("--target={}", flavour.triple()));
            args.extend(sysroot.map(|root| format!("--sysroot={}", root.display())));
        }
        // What clang's driver passes, minus compiler-rt: the runtime archive
        // carries Rust's `compiler_builtins`.
        Flavour::P1 => {
            args.push("-m".to_string());
            args.push("wasm32".to_string());
            args.extend(
                libc.iter()
                    .map(|lib| lib.join("crt1-command.o").display().to_string()),
            );
        }
    }
    args.extend(objects.iter().map(|o| o.display().to_string()));
    args.extend(super::link_pad_args());
    args.push(runtime.display().to_string());
    if flavour == Flavour::P1 {
        args.extend(
            libc.iter()
                .map(|lib| lib.join("libc.a").display().to_string()),
        );
    }
    for tokens in flags {
        match flavour {
            Flavour::P2 => args.push(format!("-Wl,{}", tokens.join(","))),
            Flavour::P1 => args.extend(tokens),
        }
    }
    args.extend(["-o".to_string(), output.display().to_string()]);
    args
}

/// `PERRY_EXTRA_LINK_ARGS` for a P1 link, which runs `wasm-ld` directly: a
/// clang-style `-Wl,a,b` becomes `a b`; anything else passes as written.
fn wasm_ld_extra_args(args: Vec<String>) -> Vec<String> {
    args.into_iter()
        .flat_map(|arg| match arg.strip_prefix("-Wl,") {
            Some(list) => list.split(',').map(str::to_string).collect(),
            None => vec![arg],
        })
        .collect()
}

/// The `wasm-ld` a P1 link runs, with its leading arguments: wasi-sdk's, else
/// one on PATH, else the lld built into this binary.
fn wasm_ld(sdk: Option<&Path>) -> Result<(PathBuf, Option<&'static str>)> {
    select_wasm_ld(
        find_tool(sdk, "wasm-ld"),
        crate::embedded_wasm_ld::AVAILABLE,
    )
}

fn select_wasm_ld(
    found: Option<PathBuf>,
    embedded: bool,
) -> Result<(PathBuf, Option<&'static str>)> {
    match found {
        Some(path) => Ok((path, None)),
        None if embedded => Ok((
            std::env::current_exe().context("locating perry to run its built-in wasm-ld")?,
            Some(crate::embedded_wasm_ld::ARG),
        )),
        None => Err(anyhow!(
            "--target wasi --wasi-preview 1 links with wasm-ld, which was not found and is not built into \
             this perry: install wasi-sdk (WASI_SDK_PATH) or put LLVM's wasm-ld (lld) on PATH"
        )),
    }
}

/// WASI uses the same feature selection and constructor registration as
/// native links. Omitting this object silently leaves optional runtime hooks
/// empty (for example Unicode normalization and URL prototype accessors).
///
/// Both flavours link the core runtime and the perry-stdlib bundle, so only
/// the runtime and stdlib features this program selects install.
pub(crate) fn feature_installer(
    flavour: Flavour,
    ctx: &super::super::CompilationContext,
    cli_features: &[String],
    objects: &[PathBuf],
    event_loop: bool,
    directory: &Path,
    verbose: u8,
) -> Result<PathBuf> {
    use crate::commands::stdlib_installs::{
        FeatureInstalls, installer_callees, runtime_installer_callees, wasi_stdlib_installs,
    };
    let selected = super::super::optimized_libs::auto_optimized_cross_features(
        ctx,
        &std::collections::BTreeSet::new(),
        cli_features,
    );
    if verbose > 0 && !ctx.dynamic_code_exclude.is_empty() {
        super::super::dynamic_code::report_still_linked(&ctx.dynamic_code_exclude, &selected);
    }
    let selected = selected
        .into_iter()
        .filter_map(|feature| feature.strip_prefix("perry-runtime/").map(str::to_string))
        .collect();
    let mut selected: std::collections::BTreeSet<String> = selected;
    // The host calls back into a program with an event loop, an addon or the
    // stdlib, so the entries its code names do not bound it.
    let entries = if event_loop || ctx.needs_stdlib || ctx.needs_ui || !cli_features.is_empty() {
        None
    } else {
        super::primitive_program::object_entries(objects)
    };
    let holds_objects = entries.as_ref().is_none_or(|entries| !entries.is_empty());
    if verbose > 0 {
        eprintln!("  object support: linked={holds_objects}, for {entries:?}");
    }
    if holds_objects {
        selected.insert("object-values".to_string());
    } else {
        // The one optional part that works on strings alone: `localeCompare`
        // compares canonical equivalents through it.
        selected.retain(|feature| feature == "string-normalize");
    }
    let symbols = runtime_installer_callees(&FeatureInstalls::Selected(selected));
    // Both archives bundle perry-stdlib (`wasi-node-modules`); its installs are
    // the program's own features plus the adapters.
    let stdlib_symbols = ctx.needs_stdlib.then(|| {
        let mut features = crate::commands::stdlib_features::compute_required_features(
            &ctx.native_module_imports,
            ctx.uses_fetch || ctx.uses_global_webfetch,
            ctx.uses_crypto_builtins,
        );
        features.extend(ctx.extra_stdlib_features.iter().copied());
        // Same gate as the native link (`optimized_libs/driver.rs`): the
        // by-value CompressionStream / DecompressionStream constructors are
        // installed only for a program that can name them.
        if features.contains("bundled-streams")
            && (ctx.uses_web_compression_stream || perry_hir::has_deferred_dynamic_code_sites())
        {
            features.insert("streams-brotli");
        }
        installer_callees(&wasi_stdlib_installs(
            &features.iter().map(|f| f.to_string()).collect(),
        ))
    });
    let bytes = perry_codegen::stubs::generate_feature_installer_object(
        &symbols,
        stdlib_symbols.as_deref(),
        &[],
        0,
        true,
        Some(flavour.target()),
    )?;
    let path = directory.join("_perry_feature_installs.o");
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Archive the reusable library objects for a separate canonical adapter link.
pub(crate) fn archive_library(
    objects: &[PathBuf],
    runtime: &Path,
    output: &Path,
    verbose: u8,
) -> Result<()> {
    let sdk = wasi_sdk(Flavour::P2)?;
    let archiver = sdk.join("bin").join(if cfg!(windows) {
        "llvm-ar.exe"
    } else {
        "llvm-ar"
    });
    // Use LLVM's Wasm-aware indexer, including on hosts whose system ar only
    // recognizes native objects. Recreate so removed modules cannot linger.
    if output.exists() {
        std::fs::remove_file(output)?;
    }
    let mut command = Command::new(&archiver);
    command.arg("crs").arg(output).args(objects);
    let status = super::super::tool_output::run_internal_tool(&mut command, verbose)?;
    if !status.success() {
        bail!("WASI static archive creation failed");
    }
    let manifest = serde_json::json!({
        "version": 1,
        "archive": output.canonicalize()?.display().to_string(),
        "entry_symbol": "perry_module_init",
        "target": "wasi",
        "link_archives": [{"role": "runtime", "path": runtime.canonicalize()?.display().to_string()}],
        "system_libraries": []
    });
    std::fs::write(
        output.with_extension("linkdeps.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;
    Ok(())
}

/// Link a proven tiny program's one object, which defines `_start`, into a
/// Preview 1 core module: no runtime archive and no libc.
pub(crate) fn link_tiny(object: &Path, output: &Path, verbose: u8) -> Result<()> {
    let sdk = find_wasi_sdk();
    let (linker, linker_arg) = wasm_ld(sdk.as_deref())?;
    let mut command = Command::new(&linker);
    command
        .args(linker_arg)
        .args(["-m", "wasm32", "--fatal-warnings"]);
    if std::env::var_os("PERRY_KEEP_SYMBOLS").is_none() {
        command.arg("--strip-all");
    }
    command
        .arg(object)
        .args(super::link_pad_args())
        .args(wasm_ld_extra_args(super::extra_link_args()))
        .arg("-o")
        .arg(output);
    if verbose > 0 {
        eprintln!("  tiny link: {command:?}");
    }
    let linked = command
        .output()
        .with_context(|| format!("running {}", linker.display()))?;
    if !linked.status.success() {
        bail!(
            "tiny-program link failed:\n{}",
            String::from_utf8_lossy(&linked.stderr).trim_end()
        );
    }
    Ok(())
}

/// Link `objects` into the WASI command component (P2) or core module (P1) at
/// `output`.
pub(crate) fn link_wasi(
    flavour: Flavour,
    web: WebRuntime,
    objects: &[PathBuf],
    runtime: &Path,
    output: &Path,
    verbose: u8,
) -> Result<()> {
    let sdk = match flavour {
        Flavour::P2 => Some(wasi_sdk(flavour)?),
        Flavour::P1 => find_wasi_sdk(),
    };
    // Match the native strip escape hatches. In particular, keep DWARF intact:
    // neither relocation compression nor wasm-opt may rewrite these offsets.
    let keep_symbols = std::env::var("PERRY_KEEP_SYMBOLS").is_ok()
        || perry_hir::compile_settings::get().debug_symbols;
    let optimizer = if keep_symbols {
        None
    } else {
        let wasm_opt = find_tool(sdk.as_deref(), "wasm-opt");
        let wasm_tools = find_tool(sdk.as_deref(), "wasm-tools");
        match (wasm_opt, wasm_tools, flavour) {
            // A core module needs no component wrapping, so no wasm-tools.
            (Some(opt), _, Flavour::P1) => Some((opt, None)),
            (Some(opt), Some(component), Flavour::P2) => Some((opt, Some(component))),
            (opt, _, _) => {
                if verbose > 0 {
                    let missing = if opt.is_none() {
                        "wasm-opt"
                    } else {
                        "wasm-tools"
                    };
                    let searched = sdk.as_ref().map_or("PATH".to_string(), |sdk| {
                        format!("{} or PATH", sdk.join("bin").display())
                    });
                    eprintln!(
                        "  wasi: skipping wasm-opt size optimization ({missing} not found in {searched})"
                    );
                }
                None
            }
        }
    };
    // Each link owns its scratch directory, including concurrent links and
    // failures. A P2 output is always a component, even without tools.
    let scratch = optimizer
        .as_ref()
        .map(|_| {
            tempfile::Builder::new()
                .prefix("perry-wasi-link-")
                .tempdir()
        })
        .transpose()?;
    let core = scratch.as_ref().map(|d| d.path().join("core.wasm"));
    let mut args = link_args(
        flavour,
        sdk.as_deref(),
        objects,
        runtime,
        core.as_deref().unwrap_or(output),
        keep_symbols,
        HostBindings::for_link(web),
    );
    // Keep the import list alive until the linker has read it. Other unresolved
    // symbols, including unsupported UI calls, remain hard link errors.
    let _dom_imports = if web.dom && flavour == Flavour::P1 {
        use std::io::Write;
        let mut file = tempfile::NamedTempFile::new()?;
        file.write_all(include_bytes!("web_dom_imports.txt"))?;
        args.push(format!("--allow-undefined-file={}", file.path().display()));
        for symbol in [
            "perry_web_callback_invoke",
            "perry_web_control_invoke",
            "perry_web_input_reserve",
            "perry_web_text_invoke",
            "perry_web_dispose",
        ] {
            args.push(format!("--export={symbol}"));
        }
        Some(file)
    } else {
        None
    };
    if web.ffi && flavour == Flavour::P1 {
        for symbol in [
            "perry_web_ffi_text",
            "perry_web_ffi_tape",
            "perry_web_ffi_count",
            "perry_web_ffi_element",
            "perry_web_ffi_reserve",
            "perry_web_ffi_string",
            "perry_web_ffi_throw",
            "perry_web_ffi_arguments",
            "perry_web_ffi_argument",
            "perry_web_ffi_call",
            "perry_web_ffi_status",
            "perry_web_ffi_closure",
            "perry_web_ffi_release",
            "perry_web_ffi_page_id",
            "perry_web_ffi_page_object",
            "perry_web_ffi_page_new",
            "js_process_pending_exit_code",
        ] {
            args.push(format!("--export={symbol}"));
        }
    }
    if optimizer.is_some() && flavour == Flavour::P2 {
        args.insert(0, "-Wl,--skip-wit-component".to_string());
    }
    let (linker, linker_arg) = match (flavour, &sdk) {
        (Flavour::P2, Some(sdk)) => (sdk_clang(sdk), None),
        _ => wasm_ld(sdk.as_deref())?,
    };
    args.splice(0..0, linker_arg.map(str::to_string));
    match flavour {
        Flavour::P2 => args.extend(super::extra_link_args()),
        Flavour::P1 => args.extend(wasm_ld_extra_args(super::extra_link_args())),
    }
    if verbose > 0 {
        eprintln!("  wasi link: {} {}", linker.display(), args.join(" "));
    }
    let out = Command::new(&linker)
        .args(&args)
        .output()
        .with_context(|| format!("running {}", linker.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let hint = if sdk.is_none() && stderr.contains("entry symbol not defined") {
            "\n\nThis wasm32-wasip1 runtime archive does not bundle wasi-libc: rebuild it with \
             scripts/wasi/wasi_build_runtime.py, or set WASI_SDK_PATH to link wasi-sdk's."
        } else if stderr.contains("undefined symbol") {
            "\n\nA symbol the WASI runtime does not provide: it bundles perry-stdlib's \
             http, fetch, zlib, crypto, events, streams and TLS modules, not the optional \
             ones (SQLite, ...)."
        } else {
            ""
        };
        return Err(anyhow!("wasi link failed:\n{}{hint}", stderr.trim_end()));
    }
    if let Some((wasm_opt, wasm_tools)) = optimizer {
        let directory = scratch.as_ref().expect("optimizer scratch directory");
        // A core module is the final product; a component is built from it.
        let optimized = if wasm_tools.is_some() {
            directory.path().join("optimized.wasm")
        } else {
            output.to_path_buf()
        };
        let mut command = Command::new(&wasm_opt);
        command
            .arg(core.as_ref().expect("linked core module"))
            .args(WASM_OPT_ARGS)
            // #10073: `--platform bun` code carries `return_call`.
            .args(perry_codegen::program_proper_tail_calls().then_some("--enable-tail-call"))
            .arg("-o")
            .arg(&optimized);
        run_size_tool(&mut command, verbose, "wasm-opt")?;
        if let Some(wasm_tools) = wasm_tools {
            // Some WASIp2 runtime dependencies still import Preview 1 (for
            // example getrandom in TCP). Preserve wasm-component-ld's default
            // reactor adapter (the core exports the Preview 2 run entry, not
            // `_start`) instead of accepting only pure Preview 2 modules.
            let adapter = directory.path().join("wasi_snapshot_preview1.reactor.wasm");
            std::fs::write(
                &adapter,
                wasi_preview1_component_adapter_provider::WASI_SNAPSHOT_PREVIEW1_REACTOR_ADAPTER,
            )?;
            let mut command = Command::new(&wasm_tools);
            command
                .arg("component")
                .arg("new")
                .arg(&optimized)
                .arg("--adapt")
                .arg(format!("wasi_snapshot_preview1={}", adapter.display()))
                .arg("-o")
                .arg(output);
            run_size_tool(&mut command, verbose, "wasm-tools component new")?;
        }
    }
    Ok(())
}

// Only enable features used by wasi-sdk/Rust. `-all` also enables proposals
// that the supported Wasmtime host cannot load.
const WASM_OPT_ARGS: &[&str] = &[
    "-Oz",
    "--enable-exception-handling",
    "--enable-bulk-memory",
    "--enable-bulk-memory-opt",
    "--enable-nontrapping-float-to-int",
    "--enable-sign-ext",
    "--enable-mutable-globals",
    "--enable-multivalue",
    "--enable-reference-types",
    "--enable-call-indirect-overlong",
];

/// Prefer companion tools in the configured wasi-sdk; allow standalone tools
/// on PATH as well. Release packaging can install both beside SDK clang.
fn find_tool(sdk: Option<&Path>, name: &str) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    sdk.map(|sdk| sdk.join("bin"))
        .into_iter()
        .chain(
            std::env::var_os("PATH")
                .iter()
                .flat_map(std::env::split_paths),
        )
        .map(|directory| directory.join(&name))
        .find(|path| path.is_file())
}

fn run_size_tool(command: &mut Command, verbose: u8, stage: &str) -> Result<()> {
    if verbose > 0 {
        eprintln!("  wasi {stage}: {command:?}");
    }
    let status = super::super::tool_output::run_internal_tool(command, verbose)
        .with_context(|| format!("running {stage}"))?;
    if !status.success() {
        bail!("WASI {stage} failed");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(flavour: Flavour, keep_symbols: bool) -> Vec<String> {
        link_host(flavour, keep_symbols, HostBindings::default())
    }

    fn link_host(flavour: Flavour, keep_symbols: bool, host: HostBindings) -> Vec<String> {
        link_args(
            flavour,
            Some(Path::new("/sdk")),
            &[PathBuf::from("a.o"), PathBuf::from("b.o")],
            Path::new("/rt/libperry_runtime.a"),
            Path::new("app.wasm"),
            keep_symbols,
            host,
        )
    }

    fn net_only() -> HostBindings {
        HostBindings {
            net: true,
            ..HostBindings::default()
        }
    }

    fn discard_only() -> HostBindings {
        HostBindings {
            discard: true,
            ..HostBindings::default()
        }
    }

    fn sysroot() -> String {
        format!(
            "--sysroot={}",
            Path::new("/sdk").join("share/wasi-sysroot").display()
        )
    }

    #[test]
    fn a_found_wasm_ld_wins_over_the_built_in_one() {
        let found = PathBuf::from("/sdk/bin/wasm-ld");
        let (linker, arg) = select_wasm_ld(Some(found.clone()), true).unwrap();
        assert_eq!((linker, arg), (found, None));

        let (linker, arg) = select_wasm_ld(None, true).unwrap();
        assert_eq!(linker, std::env::current_exe().unwrap());
        assert_eq!(arg, Some(crate::embedded_wasm_ld::ARG));

        let error = select_wasm_ld(None, false).unwrap_err().to_string();
        assert!(error.contains("not built into this perry"), "{error}");
    }

    #[test]
    fn links_a_wasip2_component_and_refuses_signature_mismatches() {
        let args = link(Flavour::P2, false);
        assert_eq!(args[0], "--target=wasm32-wasip2");
        assert_eq!(args[1], sysroot());
        assert_eq!(&args[2..5], ["a.o", "b.o", "/rt/libperry_runtime.a"]);
        for flag in [
            "-Wl,--export=cabi_realloc",
            "-Wl,--stack-first",
            "-Wl,--fatal-warnings",
            "-Wl,--strip-all",
            "-Wl,--compress-relocations",
        ] {
            assert!(args.iter().any(|a| a == flag), "{flag} missing: {args:?}");
        }
        assert_eq!(args[args.len() - 2..], ["-o", "app.wasm"]);
    }

    /// The whole P2 recipe, pinned: `--target wasi` must keep linking exactly
    /// the way it did before `--target wasip1` shared this code.
    #[test]
    fn wasip2_link_args_are_unchanged() {
        assert_eq!(
            link(Flavour::P2, false),
            [
                "--target=wasm32-wasip2",
                sysroot().as_str(),
                "a.o",
                "b.o",
                "/rt/libperry_runtime.a",
                "-Wl,--strip-all",
                "-Wl,--compress-relocations",
                "-Wl,--export=cabi_realloc",
                "-Wl,--stack-first",
                "-Wl,-z,stack-size=8388608",
                "-Wl,--fatal-warnings",
                "-o",
                "app.wasm",
            ]
        );
    }

    fn sysroot_lib(name: &str) -> String {
        Path::new("/sdk")
            .join("share/wasi-sysroot")
            .join("lib/wasm32-wasip1")
            .join(name)
            .display()
            .to_string()
    }

    /// P1 runs wasm-ld with what clang's driver gave it for the P2 recipe on
    /// the preview1 triple, minus the component allocator export (a core
    /// module) and compiler-rt (the runtime carries `compiler_builtins`).
    #[test]
    fn wasip1_links_a_core_module_without_the_component_allocator() {
        assert_eq!(
            link(Flavour::P1, false),
            [
                "-m",
                "wasm32",
                sysroot_lib("crt1-command.o").as_str(),
                "a.o",
                "b.o",
                "/rt/libperry_runtime.a",
                sysroot_lib("libc.a").as_str(),
                "--strip-all",
                "--compress-relocations",
                "--stack-first",
                "-z",
                "stack-size=8388608",
                "--fatal-warnings",
                "-o",
                "app.wasm",
            ]
        );
    }

    /// Without wasi-sdk, crt1 and libc come from the runtime archive, which
    /// bundles them; nothing else changes.
    #[test]
    fn wasip1_without_wasi_sdk_takes_libc_from_the_runtime_archive() {
        let args = link_args(
            Flavour::P1,
            None,
            &[PathBuf::from("a.o")],
            Path::new("/rt/libperry_runtime.a"),
            Path::new("app.wasm"),
            false,
            HostBindings::default(),
        );
        let with_sdk: Vec<_> = link(Flavour::P1, false)
            .into_iter()
            .filter(|arg| arg != "b.o" && !arg.contains("wasi-sysroot"))
            .collect();
        assert_eq!(args, with_sdk);
    }

    #[test]
    fn initial_directory_exports_are_web_runtime_preview_one_only() {
        let host = HostBindings {
            web: true,
            ..HostBindings::default()
        };
        let mut args = link_host(Flavour::P1, false, host);
        for flag in ["--export=chdir", "--export=malloc"] {
            args.remove(args.iter().position(|arg| arg == flag).unwrap());
        }
        assert_eq!(args, link(Flavour::P1, false));
        assert_eq!(
            link_host(Flavour::P2, false, host),
            link(Flavour::P2, false)
        );
    }

    #[test]
    fn web_loop_exports_are_opt_in_and_preview_one_only() {
        let host = HostBindings {
            web_loop: true,
            ..HostBindings::default()
        };
        let mut args = link_host(Flavour::P1, false, host);
        for symbol in [
            "js_set_event_loop_host_driven",
            "js_event_loop_host_driven",
            "perry_web_loop_turn",
        ] {
            let flag = format!("--export={symbol}");
            args.remove(args.iter().position(|arg| arg == &flag).unwrap());
        }
        assert_eq!(args, link(Flavour::P1, false));
        assert_eq!(
            link_host(Flavour::P2, false, host),
            link(Flavour::P2, false)
        );
    }

    #[test]
    fn wasip1_extra_link_args_drop_the_clang_wrapper() {
        let args = ["-Wl,-Map=x.map", "-Wl,-z,stack-size=1", "--trace"]
            .map(str::to_string)
            .to_vec();
        assert_eq!(
            wasm_ld_extra_args(args),
            ["-Map=x.map", "-z", "stack-size=1", "--trace"]
        );
    }

    /// `PERRY_WASM_NET=1` adds one flag to a P1 link and changes nothing else;
    /// a P2 link ignores it.
    #[test]
    fn net_loads_the_perry_net_imports_on_wasip1_only() {
        let plain = link(Flavour::P1, false);
        let net = link_host(Flavour::P1, false, net_only());
        assert_eq!(net.len(), plain.len() + 2);
        assert!(net.windows(2).any(|w| w == ["-u", "perry_net_host"]));
        let without: Vec<_> = net
            .iter()
            .filter(|arg| *arg != "-u" && *arg != "perry_net_host")
            .cloned()
            .collect();
        assert_eq!(without, plain);
        assert_eq!(
            link_host(Flavour::P2, false, net_only()),
            link(Flavour::P2, false)
        );
    }

    /// `PERRY_WASM_DISCARD=1` adds one flag to a P1 link and changes nothing
    /// else, and composes with `PERRY_WASM_NET=1`; a P2 link ignores it.
    #[test]
    fn discard_loads_the_host_import_on_wasip1_only() {
        const FLAG: [&str; 2] = ["-u", "perry_wasm_discard_host"];
        let plain = link(Flavour::P1, false);
        assert!(!plain.windows(2).any(|w| w == FLAG));
        let discard = link_host(Flavour::P1, false, discard_only());
        assert_eq!(discard.len(), plain.len() + 2);
        let without: Vec<_> = discard
            .iter()
            .filter(|arg| !FLAG.contains(&arg.as_str()))
            .cloned()
            .collect();
        assert_eq!(without, plain);
        let both = link_host(
            Flavour::P1,
            false,
            HostBindings {
                net: true,
                discard: true,
                ..HostBindings::default()
            },
        );
        assert!(both.windows(2).any(|w| w == FLAG));
        assert!(both.windows(2).any(|w| w == ["-u", "perry_net_host"]));
        assert_eq!(both.len(), plain.len() + 4);
        assert_eq!(
            link_host(Flavour::P2, false, discard_only()),
            link(Flavour::P2, false)
        );
    }

    #[test]
    fn keeping_symbols_preserves_debug_offsets() {
        for flavour in [Flavour::P2, Flavour::P1] {
            let args = link(flavour, true);
            assert!(!args.iter().any(|arg| arg.contains("--strip")));
            assert!(
                !args
                    .iter()
                    .any(|arg| arg.contains("--compress-relocations"))
            );
        }
    }

    #[test]
    fn flavours_map_to_their_target_names_and_triples() {
        assert_eq!(Flavour::from_target("wasi"), Some(Flavour::P2));
        assert_eq!(Flavour::from_target("wasip1"), Some(Flavour::P1));
        for other in ["wasip2", "wasm", "web", "linux", "macos", ""] {
            assert_eq!(Flavour::from_target(other), None, "{other}");
        }
        for flavour in [Flavour::P2, Flavour::P1] {
            assert_eq!(Flavour::from_target(flavour.target()), Some(flavour));
        }
        assert_eq!(Flavour::P2.triple(), "wasm32-wasip2");
        assert_eq!(Flavour::P1.triple(), "wasm32-wasip1");
    }
}
