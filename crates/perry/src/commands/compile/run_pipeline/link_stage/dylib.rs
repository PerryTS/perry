//! `--output-type dylib`: link a shared library whose symbols resolve from the
//! host at load time.

use super::super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn link(
    args: &CompileArgs,
    native_class_receipt: &Option<serde_json::Value>,
    ctx: &CompilationContext,
    exe_path: PathBuf,
    format: OutputFormat,
    is_linux: bool,
    obj_cleanup_paths: Vec<PathBuf>,
    obj_paths: Vec<PathBuf>,
    object_cache: &ObjectCache,
    target: &Option<String>,
    verbose: u8,
) -> Result<CompileResult> {
    // #6222: the link below runs the HOST toolchain. Reject a target it cannot
    // honour rather than emitting a host-arch dylib from a cross-compiled object.
    verify_dylib_target_linkable(target.as_deref())?;
    let is_dylib_windows = is_windows_target(target.as_deref());
    let has_plugin_deactivate = ctx
        .native_modules
        .values()
        .any(|m| m.exported_functions.iter().any(|(n, _)| n == "deactivate"));
    let mut cmd = if is_dylib_windows {
        // Windows — emit a .dll via lld-link. The plugin DLL's external
        // references to `perry_*` / `js_*` resolve against the host
        // process at LoadLibrary time, just like macOS
        // `-flat_namespace -undefined dynamic_lookup`.
        //
        // A .def file IS still needed here — lld-link's default is to
        // emit an empty export table, and the host's `loadPlugin` calls
        // `GetProcAddress(handle, "plugin_activate")` to find the
        // plugin's entry point. The `LIBRARY` directive names the DLL
        // and the `EXPORTS` section lists the three plugin ABI symbols
        // that the codegen layer emits for the dylib's entry module
        // (see `compile_module_entry`). `plugin_deactivate` is
        // optional and only listed when the user's `deactivate`
        // function is actually exported.
        //
        // `/FORCE:UNRESOLVED` lets the linker produce the DLL even though
        // every `perry_*` / `js_*` symbol is undefined; the loader fills
        // them in from the host at LoadLibrary time. Without it, the
        // link fails with LNK2019 on the first unresolved `js_*` symbol
        // and no DLL is emitted.
        //
        // lld-link is preferred here: it has always honored
        // /FORCE:UNRESOLVED on the LLVM .o files that Perry emits
        // (treating the missing symbols as warnings that produce a
        // runnable DLL). MSVC link.exe was historically excluded because
        // it returned 0 WITHOUT writing the DLL on this input; re-tested
        // 2026-07 against MSVC 14.50 (VS 2026 Build Tools), link.exe now
        // writes a loadable DLL (exit 0 + LNK4088, exports resolve via
        // GetProcAddress), so it is accepted as a fallback when lld-link
        // is absent. The post-link existence check below turns any older
        // toolset that still silently drops the output into an
        // actionable error instead of a mystery "file not found" later.
        // See also the cross-linker note in `select_linker_command`.
        let Some(linker) = find_lld_link()
            .or_else(|| find_llvm_tool("lld-link"))
            .or_else(|| find_msvc_link_exe(target.as_deref()))
        else {
            return Err(anyhow!(
                "Building a Windows plugin .dll requires a COFF linker and none was \
                 found. Preferred: LLVM's lld-link — install via:\n\
                 \x20  winget install LLVM.LLVM\n\
                 then open a new terminal and retry (or set PERRY_LLD_LINK to an \
                 existing lld-link.exe).\n\
                 MSVC link.exe from Visual Studio Build Tools (\"Desktop development \
                 with C++\" workload) also works as a fallback."
            ));
        };
        let mut c = Command::new(linker);
        // Both linkers need the CRT + SDK lib dirs for /defaultlib:libcmt.
        // Mirror `select_linker_command`: a host-architecture LIB is valid
        // only for a native Windows target.
        if std::env::var("LIB").is_err() || !is_native_windows_target(target.as_deref()) {
            if let Some(lib_paths) = find_msvc_lib_paths(target.as_deref()) {
                c.env("LIB", lib_paths);
            }
        }
        c.arg("/NOLOGO").arg("/DLL").arg("/FORCE:UNRESOLVED");
        let stem = exe_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("perry_plugin");
        let def_path = std::env::temp_dir().join(format!(
            "perry_plugin_dylib_{}_{}.def",
            std::process::id(),
            stem
        ));
        if let Ok(mut def_file) = std::fs::File::create(&def_path) {
            use std::io::Write;
            let _ = writeln!(def_file, "LIBRARY {}", stem);
            let _ = writeln!(def_file, "EXPORTS");
            let _ = writeln!(def_file, "    plugin_activate");
            let _ = writeln!(def_file, "    perry_plugin_abi_version");
            if has_plugin_deactivate {
                let _ = writeln!(def_file, "    plugin_deactivate");
            }
        }
        c.arg(format!("/DEF:{}", def_path.display()));
        c
    } else if is_linux {
        let mut c = Command::new("cc");
        c.arg("-shared");
        c
    } else {
        let mut c = Command::new("cc");
        c.arg("-dynamiclib");
        // #6222: propagate `--target`. Without this the driver defaults to the
        // host, so `--target ios` cross-compiled the object correctly and then
        // linked it into a *macOS* dylib. `verify_dylib_target_linkable` above
        // has already rejected any target we cannot link on this host.
        let apple_cross = target.as_deref().and_then(apple_dylib_cross_target);
        if let Some((sdk, triple)) = apple_cross {
            let sysroot = apple_sdk_sysroot(sdk)?;
            c.arg("-target").arg(triple).arg("-isysroot").arg(&sysroot);
        }
        // A plugin does not link the runtime (symbols resolve from the host at
        // `dlopen` time), so undefined symbols must be permitted either way.
        // `-flat_namespace` is a macOS-only plugin convention and is DEPRECATED
        // on the embedded Apple platforms — passing it there makes the linker
        // warn on every build for no benefit.
        if apple_cross.is_none() {
            c.arg("-flat_namespace");
        }
        c.arg("-undefined").arg("dynamic_lookup");
        c
    };

    for obj_path in &obj_paths {
        cmd.arg(obj_path);
    }
    cmd.args(link::link_pad_args());

    if is_dylib_windows {
        // MSVC link.exe takes the output path as `/OUT:<path>`, not `-o`.
        cmd.arg(format!("/OUT:{}", exe_path.display()));
        // Pull in the MSVC static C runtime (libcmt) so the CRT
        // auto-generated DllMain + `_fltused` etc. resolve. Without
        // this, `LoadLibraryW` of the plugin DLL returns
        // `ERROR_DLL_INIT_FAILED` (Win32 error 1114) because the
        // plugin's auto-emitted `DllMain` references unresolved
        // CRT symbols. `/FORCE:UNRESOLVED` lets the link succeed
        // with those still-unresolved entries, but the loader
        // fails DLL_PROCESS_ATTACH. Linking libcmt resolves
        // everything in the plugin itself.
        cmd.arg("/defaultlib:libcmt");
    } else {
        // Linux also needs the system libraries the executable link has
        // always carried (`-lm -lpthread -ldl`): LLVM lowers the math
        // intrinsics in generated closures to libm calls, and glibc's
        // `floor`/`log10` live in libm.so, so a real-app ELF dylib link
        // failed with `undefined reference to 'floor'` (#8942). They go
        // AFTER the objects — GNU ld only resolves what precedes a `-l`.
        // macOS gets libm through the implicit `-lSystem`.
        link::push_unix_dylib_output(&mut cmd, is_linux, &exe_path);
    }
    cmd.args(link::extra_link_args());

    let status = tool_output::run_internal_tool(&mut cmd, verbose)?;
    if !status.success() {
        return Err(anyhow!("Linking dylib failed"));
    }
    if is_dylib_windows && !exe_path.exists() {
        // Guard for the legacy MSVC link.exe failure mode: some toolsets
        // exit 0 under /FORCE:UNRESOLVED yet never write the DLL (the
        // reason lld-link is preferred above).
        return Err(anyhow!(
            "The linker reported success but did not write {}.\n\
             This is a known MSVC link.exe behavior with /FORCE:UNRESOLVED on \
             some toolsets. Install LLVM's lld-link and retry:\n\
             \x20  winget install LLVM.LLVM\n\
             (or set PERRY_LLD_LINK to an existing lld-link.exe).",
            exe_path.display()
        ));
    }

    match format {
        OutputFormat::Text => println!("Wrote shared library: {}", exe_path.display()),
        OutputFormat::Json => {
            println!("{{\"output\": \"{}\"}}", exe_path.display());
        }
    }

    // Clean up intermediate files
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
        is_dylib: true,
        codegen_cache_stats,
    });
}
