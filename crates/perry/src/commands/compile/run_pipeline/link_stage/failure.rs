//! Module codegen failures: the loud summary that aborts the build, and the
//! empty init stubs `PERRY_ALLOW_PARTIAL_CODEGEN=1` links instead.

use super::super::*;

pub(super) fn link_empty_stubs(
    ctx: &CompilationContext,
    failed_modules: &Vec<String>,
    obj_cleanup_paths: &mut Vec<PathBuf>,
    obj_fingerprints: &mut Vec<Option<String>>,
    obj_paths: &mut Vec<PathBuf>,
    object_output_dir: &PathBuf,
    target: &Option<String>,
) -> Result<()> {
    if !failed_modules.is_empty() {
        // The loud failure summary + abort already ran earlier (right
        // after the parallel compile loop). #3527: reaching this block
        // with a non-empty `failed_modules` now implies the caller set
        // `PERRY_ALLOW_PARTIAL_CODEGEN=1` — without it, any module failure
        // returns `Err` up there. So by the time we get here we know the
        // entry module compiled OK and every entry in `failed_modules` is
        // a non-entry module the caller has explicitly opted to stub out
        // so the binary can still link.
        // Generate one empty `<prefix>__init` per failed module — the
        // entry main and any consumer module call each non-entry init
        // in order, so the symbols need to exist or the linker fails.
        //
        // #837 fix: the old format was `_perry_init_<sanitized>`, which
        // was the naming convention before the codegen switched to
        // `<prefix>__init` for module initializers (see
        // crates/perry-codegen/src/codegen.rs:4668). The stub symbols
        // never matched the consumer-side declarations, so any program
        // with a failed-but-stubbable module dep — for example uuid's
        // sha1.js, which v5.js imports and the codegen can't yet lower
        // because of Uint8Array.of with 20 args — failed at link with
        // `Undefined symbols: _<prefix>__init`. Tracking the codegen
        // naming closes the link without papering over the underlying
        // module-failure: the binary still links, the stubbed module
        // body is inert, and any actual call into the missing exports
        // remains the symptom that surfaces the real bug.
        let sanitize_module_name = perry_codegen::symbol_names::module_prefix;
        let stub_init_names: Vec<String> = failed_modules
            .iter()
            .map(|m| format!("{}__init", sanitize_module_name(m)))
            .collect();
        // #903 follow-up (uuid regression): also emit closure-wrapper
        // stubs for the named exports of each failed module. Pre-#903 a
        // consumer's `import sha1 from "./sha1.js"` collided in the
        // shared `import_function_prefixes["default"]` slot with the
        // same file's `import v35 from "./v35.js"`, so the consumer-
        // side reference resolved to v35.js's wrapper symbol — which
        // existed because v35.js compiles fine. #903 corrected the
        // resolution so each default binding tracks its own source,
        // which surfaced uuid's preexisting sha1.js codegen failure
        // (`Uint8Array.of` with 20 args bails at lower_call.rs:~3226)
        // as a link error: `__perry_wrap_perry_fn_<sha1.js>__default`
        // is referenced by v5.js but never defined because sha1.js's
        // compile aborted before reaching the wrapper-emission loops
        // in codegen.rs:~2697 / ~2810.
        //
        // The link error is the symptom; the root cause (sha1.js
        // codegen) stays open. Emit no-op wrapper stubs so the link
        // succeeds — consumers that never call into the failed module
        // (uuid `v4()` is the canonical case; it doesn't use sha1)
        // run correctly, and consumers that DO call in observe a
        // NaN-boxed undefined return value (matching the inert
        // `__init` behavior).
        let mut stub_wrapper_names: Vec<String> = Vec::new();
        let mut stub_func_names: Vec<String> = Vec::new();
        for module_name in failed_modules.iter() {
            let prefix = sanitize_module_name(module_name);
            // Look up the module's HIR (parse + lower succeeded; only
            // codegen failed, so the exports are known). The
            // `failed_modules` entry is `hir.name` from the codegen
            // error message at the par_iter site, not the original
            // path key, so iterate the native_modules map to find
            // the matching HIR.
            let Some(hir) = ctx.native_modules.values().find(|h| h.name == *module_name) else {
                continue;
            };
            for export in &hir.exports {
                if let perry_hir::Export::Named { local, exported } = export {
                    // An importer may name the export's origin instead.
                    let origin = hir.declared_export_origin(local, exported);
                    for name in [Some(exported), origin].into_iter().flatten() {
                        // Closure-wrapper form: consumer reads the import
                        // as a function value (`js_closure_alloc_singleton(
                        // @__perry_wrap_perry_fn_<src>__<name>)`).
                        let wrap_sym = perry_codegen::symbol_names::function_wrapper(&prefix, name);
                        stub_wrapper_names.push(wrap_sym);
                        // Direct-call form: consumer invokes the import
                        // by name (`perry_fn_<src>__<name>(args…)`). For
                        // a failed module the function never received a
                        // body, so emit a nullary stub returning undefined.
                        // The link only cares about the symbol existing;
                        // an arity mismatch at the call site lowers to an
                        // LLVM `call` with whatever args the consumer
                        // pushed — the body just discards them and
                        // returns undefined. Same fallback shape the
                        // empty `<prefix>__init` stub uses.
                        let direct_sym = perry_codegen::symbol_names::function(&prefix, name);
                        stub_func_names.push(direct_sym);
                    }
                }
            }
        }
        // Combine the `__init` stubs and the direct-call stubs into
        // one `missing_func_symbols` bucket — both share the nullary-
        // returning-undefined shape. Dedup to keep LLVM from
        // complaining about duplicate definitions in case the same
        // export is named twice (e.g. an alias).
        stub_func_names.extend(stub_init_names);
        stub_func_names.sort();
        stub_func_names.dedup();
        stub_wrapper_names.sort();
        stub_wrapper_names.dedup();
        if !stub_func_names.is_empty() || !stub_wrapper_names.is_empty() {
            let stub_bytes = perry_codegen::stubs::generate_stub_object_full(
                &[],
                &stub_func_names,
                &[],
                &stub_wrapper_names,
                target.as_deref(),
            )?;
            let stub_path = object_output_dir.join("_perry_failed_stubs.o");
            fs::write(&stub_path, &stub_bytes)?;
            obj_cleanup_paths.push(stub_path.clone());
            obj_paths.push(stub_path);
            obj_fingerprints.push(None);
        }
    }
    Ok(())
}

pub(super) fn summarize(
    args: &CompileArgs,
    ctx: &CompilationContext,
    entry_path: &PathBuf,
    failed_modules: &Vec<String>,
    object_output_dir: &PathBuf,
    object_staging: &Option<super::super::super::object_staging::StagingDir>,
    use_color: bool,
) -> Result<()> {
    let entry_module_name: Option<String> =
        ctx.native_modules.get(entry_path).map(|h| h.name.clone());
    if !failed_modules.is_empty() {
        let entry_failed = entry_module_name
            .as_deref()
            .map(|name| failed_modules.iter().any(|m| m == name))
            .unwrap_or(false);

        // #3527: a per-module codegen failure produces a broken (or empty
        // stub) object. The driver historically linked empty `<prefix>__init`
        // stubs for *non-entry* failed modules and still reported success
        // (`COMPILE_EXIT=0`). For a real program that's a false positive: the
        // textbook Express app surfaced 49 modules failing codegen, linked
        // anyway, and `Bus error: 10`d at launch with zero output. The exit
        // code lied. Default to aborting the build on ANY module codegen
        // failure so the failure is visible in the exit status. The old
        // stub-link path — genuinely useful for the iterative "peel back one
        // blocker at a time" debugging the issue author did — stays available
        // behind `PERRY_ALLOW_PARTIAL_CODEGEN=1`.
        let allow_partial = std::env::var_os("PERRY_ALLOW_PARTIAL_CODEGEN").is_some();
        // A failed entry module always aborts: its `main` symbol is required
        // by the linker and an empty `<prefix>__init` stub doesn't satisfy
        // it. A non-entry failure aborts unless the partial-codegen hatch is
        // set.
        let will_abort = entry_failed || !allow_partial;

        let bar = "═".repeat(72);
        let (red_on, red_off, bold_on, bold_off) = if use_color {
            ("\x1b[1;31m", "\x1b[0m", "\x1b[1m", "\x1b[0m")
        } else {
            ("", "", "", "")
        };
        eprintln!();
        eprintln!("{}{}{}", red_on, bar, red_off);
        if entry_failed {
            eprintln!(
                "{}✗ ENTRY MODULE FAILED TO COMPILE — REFUSING TO LINK{}",
                red_on, red_off
            );
        } else if will_abort {
            eprintln!(
                "{}✗ {} module(s) failed to compile — REFUSING TO LINK{}",
                red_on,
                failed_modules.len(),
                red_off
            );
        } else {
            eprintln!(
                "{}⚠ {} module(s) failed to compile — linking with empty stubs{}",
                red_on,
                failed_modules.len(),
                red_off
            );
        }
        eprintln!("{}{}{}", red_on, bar, red_off);
        eprintln!();
        for m in failed_modules.iter() {
            let is_entry = Some(m.as_str()) == entry_module_name.as_deref();
            let marker = if is_entry { " (entry)" } else { "" };
            eprintln!("  - {}{}{}{}", bold_on, m, marker, bold_off);
        }
        eprintln!();
        // #7167 failure policy: say where the objects of the modules that DID
        // compile are, and how to keep them. On `--no-link` they are already
        // the user's files at `-o` and nothing removes them; when linking,
        // the staging directory is removed on the way out (by `Drop`) unless
        // `--keep-intermediates` was given, so name both the path and the
        // flag rather than deleting in silence.
        if will_abort {
            match &object_staging {
                Some(staging) if args.keep_intermediates => eprintln!(
                    "Objects for the modules that compiled are kept in {} \
                     (--keep-intermediates).\n",
                    staging.path().display()
                ),
                Some(staging) => eprintln!(
                    "Objects for the modules that compiled were staged in {} and are \
                     removed on exit;\nre-run with --keep-intermediates to keep them. \
                     Diagnosing a codegen failure normally\nwants the IR instead \
                     (PERRY_LLVM_KEEP_IR=1).\n",
                    staging.path().display()
                ),
                None => eprintln!(
                    "Objects for the modules that compiled were written to {} and are \
                     left in place.\n",
                    object_output_dir.display()
                ),
            }
        }
        if entry_failed {
            eprintln!("Aborting: the entry module's `main` symbol is required by the linker.");
            eprintln!("Fix the codegen errors above (search for `Error compiling module`)");
            eprintln!("and re-run. The driver previously emitted an empty `<prefix>__init`");
            eprintln!("stub here and continued to link, which produced the misleading");
            eprintln!("`Undefined symbols: \"_main\"` error far downstream.");
            eprintln!();
            return Err(anyhow!(
                "entry module '{}' failed to compile (see errors above)",
                entry_module_name.as_deref().unwrap_or("?")
            ));
        } else if will_abort {
            eprintln!(
                "Aborting: {} module(s) above failed codegen. Linking the surviving",
                failed_modules.len()
            );
            eprintln!("objects with empty stubs would produce a binary that crashes (Bus");
            eprintln!("error / SIGSEGV) the moment any code in a failed module runs — so the");
            eprintln!("build fails here rather than emitting a misleading COMPILE_EXIT=0.");
            eprintln!();
            eprintln!("Fix the codegen errors above (search for `Error compiling module`),");
            eprintln!("or set `PERRY_ALLOW_PARTIAL_CODEGEN=1` to link empty `<prefix>__init`");
            eprintln!("stubs for the failed modules and surface deeper errors during");
            eprintln!("iterative debugging (the resulting binary is inert/unsafe in those");
            eprintln!("modules and may crash at runtime).");
            eprintln!();
            return Err(anyhow!(
                "{} module(s) failed to compile (see errors above); set \
                 PERRY_ALLOW_PARTIAL_CODEGEN=1 to link empty stubs anyway",
                failed_modules.len()
            ));
        } else {
            eprintln!("PERRY_ALLOW_PARTIAL_CODEGEN=1 set: continuing with linking. Empty");
            eprintln!("`<prefix>__init` stubs will be emitted for the failed modules so the");
            eprintln!("binary still links, but any code in those modules will be inert at");
            eprintln!("runtime (and may crash if actually invoked).");
            eprintln!();
        }
    }
    Ok(())
}
