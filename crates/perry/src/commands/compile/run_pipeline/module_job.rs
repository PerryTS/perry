//! One module's codegen job: an object-cache lookup or a fresh compile,
//! then the object artifact the link stage consumes.

use super::*;

/// The orchestrator state every module codegen job reads.
pub(super) struct ModuleJobEnv<'a> {
    pub(super) args: &'a CompileArgs,
    pub(super) cache_target_dir: &'a str,
    pub(super) codegen_modules_completed: &'a AtomicUsize,
    pub(super) codegen_modules_started: &'a AtomicUsize,
    pub(super) codegen_progress_enabled: bool,
    pub(super) codegen_started: Instant,
    pub(super) ctx: &'a CompilationContext,
    pub(super) no_link_destination: &'a super::super::object_staging::NoLinkDestination,
    pub(super) object_cache: &'a ObjectCache,
    pub(super) object_output_dir: &'a PathBuf,
    pub(super) perry_version: &'a str,
    pub(super) program_providers: &'a std::sync::Arc<perry_codegen::ext_registry::ProviderSet>,
    pub(super) program_static_seeds: &'a std::sync::Mutex<BTreeMap<u32, perry_codegen::BirthShape>>,
    pub(super) progress: &'a VerboseProgress,
    pub(super) total_codegen_modules: usize,
    pub(super) typed_feedback: &'a Option<perry_codegen::typed_feedback_profile::Session>,
}

pub(super) fn compile_module_job(
    env: &ModuleJobEnv<'_>,
    path: &PathBuf,
    owned_hir: perry_hir::Module,
    opts: Result<perry_codegen::CompileOptions, String>,
) -> Result<NativeObjectArtifact, String> {
    let ModuleJobEnv {
        args,
        cache_target_dir,
        codegen_modules_completed,
        codegen_modules_started,
        codegen_progress_enabled,
        codegen_started,
        ctx,
        no_link_destination,
        object_cache,
        object_output_dir,
        perry_version,
        program_providers,
        program_static_seeds,
        progress,
        total_codegen_modules,
        typed_feedback,
    } = *env;
    let hir_module = &owned_hir;
    let module_name = hir_module.name.clone();
    let _completion = ModuleCodegenCompletion {
        completed: &codegen_modules_completed,
        total: total_codegen_modules,
        started: codegen_started,
        enabled: codegen_progress_enabled,
    };
    // Compile this module to LLVM IR (or .ll text in bitcode-link mode).
    // Linking builds return an artifact for the linker. `--no-link`
    // writes each cold object in this worker as soon as it is ready so
    // a large graph does not retain every object byte until all module
    // jobs finish.
    let codegen_index = codegen_modules_started.fetch_add(1, Ordering::Relaxed) + 1;
    progress.record(ProgressSnapshot {
        stage: "codegen",
        module_path: Some(path),
        module_name: Some(&hir_module.name),
        visited: Some(codegen_index),
        total: Some(total_codegen_modules),
        collected: Some(total_codegen_modules),
        ..Default::default()
    });
    let opts = opts?;
    // V2.2 + #686 object cache lookup. The key hashes every
    // codegen-affecting field of `opts` together with this
    // module's post-transform HIR fingerprint and the perry
    // version. A hit returns the exact `.o` bytes we emitted
    // the last time opts + HIR were identical — cross-run bit
    // identity, not just semantic equivalence.
    //
    // The HIR fingerprint is computed inside this rayon job
    // (paralelizes the cost across modules and avoids an extra
    // serial O(modules) pass). Crucially, every HIR-mutating
    // pass (inline_functions, unroll_static_loops, prop_cse,
    // inline_finally_into_returns, transform_async_to_generator,
    // transform_generators per-module; transform_js_imports,
    // fix_local_native_instances, fix_cross_module_native_instances,
    // monomorphize_module, perry_codegen_arkts::emit_index_ets,
    // perry_transform::i18n::apply_i18n, fix_imported_enums
    // cross-module) has already run by the time we get here, so
    // the hash captures the exact tree that `compile_module`
    // will consume. `compile_module` takes `&Module` (shared
    // reference) — see crates/perry-codegen/src/codegen.rs:388 —
    // so it cannot mutate the HIR after the hash is taken.
    let (cache_key, hir_hash_for_diag) = if object_cache.is_enabled() {
        let hir_hash = perry_hir::stable_hash::hash_module(hir_module);
        let mut object_hash = super::super::defines::object_hash(hir_hash, &ctx.expression_defines);
        // `--source-root` also changes the path keys codegen interns for
        // dynamic imports and workers, which the HIR hash does not see.
        if let Some(remap) = perry_hir::source_remap::fingerprint() {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            object_hash.hash(&mut hasher);
            remap.hash(&mut hasher);
            object_hash = hasher.finish();
        }
        (
            Some(compute_object_cache_key(&opts, object_hash, perry_version)),
            Some(hir_hash),
        )
    } else {
        (None, None)
    };
    let obj_name = native_object_file_stem(&hir_module.name);
    let ext = "o";
    // #7167: on `--no-link` the emitted object is the product, so it
    // is written where `-o` points (verbatim, for the single-module
    // case) rather than into a temp directory nobody deletes. When
    // linking, `object_output_dir` is the staging dir and the two
    // agree.
    let obj_path = if args.no_link {
        no_link_destination.artifact_path(&obj_name, ext)
    } else {
        object_output_dir.join(format!("{}.{}", obj_name, ext))
    };

    if let Some((key, cached_path, ffi_symbols, seeds)) = cache_key.and_then(|k| {
        object_cache
            .lookup_path_with_ffi(k)
            .map(|(p, s, seeds)| (k, p, s, seeds))
    }) {
        let cached_symbols: Vec<&str> = ffi_symbols.iter().map(String::as_str).collect();
        validate_module_ffi_symbols(
            &ctx.native_routing,
            &hir_module.name,
            "cached",
            &cached_symbols,
        )?;
        // Design step 4: a hit replays the module's static shape
        // seeds exactly as the skipped codegen reported them, so the
        // seed unit is the same cold and warm. A sidecar that does not
        // decode was already a miss in the lookup, so a hit never drops
        // a seed.
        program_static_seeds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(seeds);
        // #6439: a hit skips `compile_module`, so the manifest stored
        // beside the `.o` stands in for its emissions and is checked
        // against the providers computed from HIR, exactly as a fresh
        // compile is: the same source links (or is refused) the same
        // way cold and warm.
        check_module_providers(&program_providers, &hir_module.name, &cached_symbols)?;
        // #7167: `-o` must name the same file whether the object cache
        // was warm or cold. A linking compile can hand the linker the
        // cache path directly — the bytes are the bytes and nothing
        // else looks at them — but `--no-link` promised the user a file
        // at `-o`, so a hit has to materialise one there too. Copy
        // rather than hand back the cache path: the cache entry is
        // shared with every other build and must not become an output
        // the user may overwrite or delete.
        let hit_path = if args.no_link {
            fs::copy(&cached_path, &obj_path).map_err(|e| {
                format!(
                    "failed to write cached object to {}: {}",
                    obj_path.display(),
                    e
                )
            })?;
            obj_path
        } else {
            cached_path
        };
        return Ok(NativeObjectArtifact {
            path: hit_path,
            bytes: None,
            fingerprint: format!("cache:{:016x}", key),
            cleanup_after_link: false,
            // The *cache* was reused either way — that is what the
            // hit/miss stats and the `--keep-intermediates` exemption
            // are about. The label printed below keys on whether the
            // path we are reporting is the cache's or the user's.
            reused_cache_path: true,
            stored_cache_path: false,
        });
    }

    // PERRY_DEV_VERBOSE=1: report the per-module HIR + cache key on
    // every miss, so a user can diff hashes between builds and answer
    // "why didn't my cosmetic edit hit?" (#686 acceptance criterion).
    if let (Some(k), Some(hh)) = (cache_key, hir_hash_for_diag) {
        if std::env::var("PERRY_DEV_VERBOSE").as_deref() == Ok("1") {
            eprintln!(
                "  • cache miss: {} hir={:016x} key={:016x}",
                hir_module.name, hh, k
            );
        }
        // PERRY_CACHE_DEBUG_HIR=1: also dump the post-transform HIR of
        // misses to <cache_dir>/debug/<key>.txt so a user can diff two
        // miss-dumps and see exactly what differed. Best-effort — IO
        // errors never fail the build.
        if std::env::var("PERRY_CACHE_DEBUG_HIR").as_deref() == Ok("1") {
            let dump_dir = ctx.cache_dir.join("debug");
            if std::fs::create_dir_all(&dump_dir).is_ok() {
                let dump_path = dump_dir.join(format!("{:016x}.txt", k));
                let _ = std::fs::write(
                    &dump_path,
                    format!(
                        "module: {}\npath: {}\nhir_hash: {:016x}\ncache_key: {:016x}\n\n{:#?}\n",
                        hir_module.name,
                        path.display(),
                        hh,
                        k,
                        hir_module,
                    ),
                );
            }
        }
    }
    progress.heartbeat(ProgressSnapshot {
        stage: "codegen",
        module_path: Some(path),
        module_name: Some(&hir_module.name),
        visited: Some(codegen_index),
        total: Some(total_codegen_modules),
        collected: Some(total_codegen_modules),
        ..Default::default()
    });
    // #6439: capture which ext_registry FFI symbols this module's
    // codegen emits, so the manifest stored beside the `.o` can
    // replay them on a later cache hit. Scoped tightly around
    // `compile_module` — `perry-codegen` uses no rayon, so
    // everything recorded on this worker thread between these two
    // calls belongs to this module and nothing else.
    perry_codegen::ext_registry::begin_module_capture();
    let compiled = if let Some(session) = &typed_feedback {
        let result = super::super::typed_feedback_profile::compile(
            session,
            hir_module,
            opts,
            path,
            perry_version,
        );
        drop(owned_hir);
        result
    } else {
        let unit_cache_dir = cache_key.map(|key| {
            ctx.cache_dir
                .join("codegen-units-v1")
                .join(cache_target_dir)
                .join(format!("{key:016x}"))
        });
        perry_codegen::unit_cache::with_module_cache(unit_cache_dir, || {
            perry_codegen::compile_module_owned(owned_hir, opts)
        })
    };
    let module_static_seeds = perry_codegen::take_module_static_seeds();
    let object_code = compiled.map_err(|e| {
        perry_codegen::ext_registry::take_module_capture();
        format!(
            "Error compiling module '{}' ({}) with --backend llvm: {:#}",
            module_name,
            path.display(),
            e
        )
    })?;
    let emitted_ffi_symbols = perry_codegen::ext_registry::take_module_capture();
    check_module_providers(&program_providers, &module_name, &emitted_ffi_symbols)?;
    validate_module_ffi_symbols(
        &ctx.native_routing,
        &module_name,
        "compiled",
        &emitted_ffi_symbols,
    )?;
    program_static_seeds
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extend(module_static_seeds.iter().cloned());
    let object_fingerprint = cache_key
        .map(|k| format!("cache:{:016x}", k))
        .unwrap_or_else(|| format!("bytes:{:016x}", djb2_hash(&object_code)));
    if let Some(cached_path) = cache_key.and_then(|k| {
        // Manifest first: a `.o` visible without its manifest reads
        // as a miss to a concurrent build (correct, just a wasted
        // recompile), whereas the reverse ordering can never mislead.
        object_cache.store_ffi_manifest(k, &emitted_ffi_symbols);
        // Seeds the sidecar cannot replay exactly leave no entry: the
        // next build recompiles this module instead of linking another
        // seed set.
        object_cache
            .store_static_seeds(k, &module_static_seeds)
            .then(|| object_cache.store_and_get_path(k, &object_code))
            .flatten()
    }) {
        // #7167: handing back the cache path saves a copy for a
        // compile that is going to *link* — the linker is the only
        // reader and the bytes are the bytes. `--no-link` promised the
        // user a file at `-o`, so it keeps the store (a later build
        // still hits) but falls through to write the object it just
        // produced to the destination. Otherwise `-o` would be honoured
        // only with the cache disabled, which is the cache-warmth
        // dependence this destination rule exists to avoid.
        if !args.no_link {
            return Ok(NativeObjectArtifact {
                path: cached_path,
                bytes: None,
                fingerprint: object_fingerprint,
                cleanup_after_link: false,
                reused_cache_path: false,
                stored_cache_path: true,
            });
        }
    }
    // A no-link build's object is the final product. Flush it from the
    // module worker instead of collecting its bytes in
    // `compile_results`: multi-thousand-module graphs otherwise hold
    // gigabytes of completed objects at once and can exhaust host
    // commit before the deferred parallel-write phase begins. Module
    // destinations are unique, so the existing codegen pool already
    // provides safe parallel I/O here.
    if args.no_link {
        fs::write(&obj_path, &object_code)
            .map_err(|e| format!("failed to write object file {}: {}", obj_path.display(), e))?;
        return Ok(NativeObjectArtifact {
            path: obj_path,
            bytes: None,
            fingerprint: object_fingerprint,
            cleanup_after_link: false,
            reused_cache_path: false,
            stored_cache_path: false,
        });
    }
    Ok(NativeObjectArtifact {
        path: obj_path,
        bytes: Some(object_code),
        fingerprint: object_fingerprint,
        cleanup_after_link: true,
        reused_cache_path: false,
        stored_cache_path: false,
    })
}

struct ModuleCodegenCompletion<'a> {
    completed: &'a AtomicUsize,
    total: usize,
    started: Instant,
    enabled: bool,
}

impl Drop for ModuleCodegenCompletion<'_> {
    fn drop(&mut self) {
        let done = self.completed.fetch_add(1, Ordering::Relaxed) + 1;
        if !self.enabled || self.total == 0 {
            return;
        }
        let report_step = (self.total / 20).max(1);
        if done != self.total && done % report_step != 0 {
            return;
        }
        let elapsed = self.started.elapsed().as_secs_f64();
        let eta = if done < self.total {
            elapsed * self.total.saturating_sub(done) as f64 / done as f64
        } else {
            0.0
        };
        eprintln!(
            "[perry] codegen: modules finished {done}/{} ({:.0}%; {:.1} min elapsed; ETA ~{:.1} min)",
            self.total,
            done as f64 * 100.0 / self.total as f64,
            elapsed / 60.0,
            eta / 60.0
        );
    }
}
