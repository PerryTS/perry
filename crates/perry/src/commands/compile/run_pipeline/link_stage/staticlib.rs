//! `--output-type staticlib`: archive the objects for a host program to link.

use super::super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn link(
    args: &CompileArgs,
    compiled_features: &[String],
    native_class_receipt: &Option<serde_json::Value>,
    ctx: &CompilationContext,
    exe_path: PathBuf,
    format: OutputFormat,
    obj_cleanup_paths: Vec<PathBuf>,
    obj_paths: Vec<PathBuf>,
    atom_image: Option<PathBuf>,
    object_cache: &ObjectCache,
    optimized_libs: &OptimizedLibs,
    stdlib_lib_resolved: &Option<PathBuf>,
    target: &Option<String>,
    verbose: u8,
    wasm_host_lib_resolved: &Option<PathBuf>,
) -> Result<CompileResult> {
    let runtime_lib_for_manifest = find_runtime_library(target.as_deref()).ok();
    if let Some(runtime) = &runtime_lib_for_manifest {
        ensure_runtime_library_compatible(runtime)?;
    }
    let windows_target = is_windows_target(target.as_deref());
    // Best-effort: drop a stale archive first so `ar` doesn't append to a
    // previous build's contents.
    let _ = fs::remove_file(&exe_path);
    let mut cmd = if windows_target {
        // Archiver precedence (2026-07 audit): MSVC `lib.exe` when a
        // Visual Studio install (or a vcvars prompt) provides one, else
        // LLVM's `llvm-lib` — a drop-in lib.exe replacement that ships
        // with `winget install LLVM.LLVM`, i.e. the lightweight-toolchain
        // path from `perry setup windows` — else `llvm-ar --format=coff`
        // as a last resort (rustup's llvm-tools carries llvm-ar but not
        // llvm-lib). Previously this spawned `lib.exe` unconditionally,
        // so LLVM+xwin users got a raw "program not found" spawn error.
        let Some(archiver) = find_windows_archiver() else {
            return Err(anyhow!(
                "No Windows archiver found for --output-type staticlib. Perry needs \
                 MSVC lib.exe, or LLVM's llvm-lib / llvm-ar. Pick whichever is \
                 lighter for you:\n\
                 \n\
                 \x20  A) Lightweight (LLVM, no Visual Studio needed):\n\
                 \x20       winget install LLVM.LLVM\n\
                 \n\
                 \x20  B) MSVC (Visual Studio Build Tools + C++ workload):\n\
                 \x20       Visual Studio Installer → Modify → \"Desktop development with C++\"\n\
                 \x20       or: winget install Microsoft.VisualStudio.2022.BuildTools --override \
                 \"--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended\"\n\
                 \n\
                 Then open a new terminal and retry. Run `perry doctor` to verify."
            ));
        };
        windows_archiver_command(&archiver, &exe_path)
    } else {
        let mut c = Command::new("ar");
        // `c` create, `r` insert/replace, `s` write index. Matches what
        // rustc invokes via cc-rs for `crate-type = staticlib`.
        c.arg("crs").arg(&exe_path);
        c
    };
    for obj_path in &obj_paths {
        cmd.arg(obj_path);
    }
    // A Darwin archive without perry-ext-net carries the lazy hook's null:
    // the host's link pulls it for the runtime's weak reference.
    let apple = matches!(
        target
            .as_deref()
            .map_or(Some(std::env::consts::OS), perry_codegen::target_os_of),
        Some("macos" | "ios" | "tvos" | "watchos" | "visionos")
    );
    if let Some(object) = link::absent_hook_object(
        apple,
        target.as_deref(),
        &optimized_libs.well_known_libs,
        &ctx.cache_dir,
    )? {
        cmd.arg(object);
    }
    let status = tool_output::run_internal_tool(&mut cmd, verbose)?;
    if !status.success() {
        return Err(anyhow!("Archiving staticlib failed"));
    }

    match format {
        OutputFormat::Text => println!("Wrote static archive: {}", exe_path.display()),
        OutputFormat::Json => {
            println!("{{\"output\": \"{}\"}}", exe_path.display());
        }
    }

    // SEEDEXT1: the program's atom image (`_perry_atom_image.o`, laid out for
    // the runtime archive this compile found) goes beside the archive as
    // `<stem>.atom_image.o`, an object the host links explicitly: a member
    // of the archive would never be pulled (the runtime's weak image symbol
    // already resolves). Without an image a stale one is removed, so a host
    // never links a previous build's image.
    let atom_image_path = exe_path.with_extension("atom_image.o");
    let atom_image_path = match atom_image {
        Some(image) => {
            fs::copy(&image, &atom_image_path)?;
            if let OutputFormat::Text = format {
                println!("Wrote atom image object: {}", atom_image_path.display());
            }
            Some(atom_image_path)
        }
        None => {
            let _ = fs::remove_file(&atom_image_path);
            None
        }
    };

    // #1088 follow-up: emit `<output>.linkdeps.json` next to the archive
    // so the host's build system can discover exactly which extra
    // archives it must add to its own link line. Perry already resolved
    // this set above (build_optimized_libs, the well-known table flips,
    // jsruntime / wasm-host finders) — emit it as a machine-readable
    // sidecar instead of forcing hosts to scrape the build log or
    // re-derive it from `well_known_bindings.toml`.
    // `libfoo.a` -> `libfoo.linkdeps.json`, `foo.lib` -> `foo.linkdeps.json`.
    // Drops the archive extension so the sidecar isn't named
    // `*.a.linkdeps.json`, which trips some tooling that strips file
    // extensions to derive a target's "name".
    let manifest_path = exe_path.with_extension("linkdeps.json");
    let mut link_archives: Vec<serde_json::Value> = Vec::new();
    let push_archive = |link_archives: &mut Vec<serde_json::Value>, role: &str, path: &Path| {
        let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        link_archives.push(serde_json::json!({
            "role": role,
            "path": abs.display().to_string(),
        }));
    };
    if let Some(p) = &runtime_lib_for_manifest {
        push_archive(&mut link_archives, "runtime", p);
    }
    if let Some(p) = &stdlib_lib_resolved {
        push_archive(&mut link_archives, "stdlib", p);
    }
    if let Some(p) = &wasm_host_lib_resolved {
        push_archive(&mut link_archives, "wasm-host", p);
    }
    if ctx.needs_ui {
        if let Some(p) = find_ui_library(target.as_deref()) {
            push_archive(&mut link_archives, "ui", &p);
        }
    }
    for p in &optimized_libs.well_known_libs {
        push_archive(&mut link_archives, "well-known", p);
    }
    let archive_abs = exe_path.canonicalize().unwrap_or_else(|_| exe_path.clone());
    let manifest = serde_json::json!({
        "version": 1,
        "archive": archive_abs.display().to_string(),
        "entry_symbol": if args.native_browser_code_type.is_some() {
            "perry_module_eval_v2"
        } else {
            "perry_module_init"
        },
        "browser_code_type": args.native_browser_code_type.map(|goal| goal.hir() as u32),
        "entry_abi_version": if args.native_browser_code_type.is_some() { 2 } else { 1 },
        "target": target.clone().unwrap_or_else(|| "native".to_string()),
        "link_archives": link_archives,
        "link_objects": atom_image_path
            .iter()
            .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()).display().to_string())
            .collect::<Vec<_>>(),
        "link_args": link::staticlib_link_args(
            &ctx,
            target.as_deref(),
            &optimized_libs.well_known_libs,
            compiled_features,
        ),
    });
    if let Err(e) = fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap_or_default(),
    ) {
        // Best-effort: a failed sidecar write shouldn't fail the
        // build — the archive is the load-bearing artifact, the
        // manifest is convenience. Surface the error so the host
        // can fall back to scraping `--verbose` output if needed.
        eprintln!(
            "warning: failed to write linkdeps manifest at {}: {}",
            manifest_path.display(),
            e
        );
    } else if let OutputFormat::Text = format {
        println!("Wrote link manifest: {}", manifest_path.display());
    }

    if !args.keep_intermediates {
        for obj_path in &obj_cleanup_paths {
            let _ = fs::remove_file(obj_path);
        }
        // The staging directory itself is removed by `StagingDir`'s
        // `Drop` (#7167), so every exit — including the `?`s between here
        // and there — cleans up through one site rather than three that
        // each have to remember. This loop stays because
        // `obj_cleanup_paths` also holds objects from *outside* the
        // staging dir (the bitcode-link merge output, the embedded-JS
        // object under `perry-embed-<pid>/`).
    }

    let codegen_cache_stats = if object_cache.is_enabled() {
        Some((
            object_cache.hits(),
            object_cache.misses(),
            object_cache.stores(),
            object_cache.store_errors(),
        ))
    } else {
        None
    };
    super::super::super::native_class_ids::write_receipt(
        &args.native_class_id_receipt,
        native_class_receipt,
        std::slice::from_ref(&exe_path),
    )?;
    return Ok(CompileResult {
        output_path: exe_path,
        target: target.clone().unwrap_or_else(|| "native".to_string()),
        bundle_id: None,
        // Reuse the dylib flag downstream — both library outputs share the
        // "no embedded event loop, host drives `perry_module_init`" shape.
        is_dylib: true,
        codegen_cache_stats,
    });
}
