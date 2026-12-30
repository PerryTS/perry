//! One module's codegen job: an object-cache lookup or a fresh compile,
//! then the object artifact the link stage consumes.

use super::*;

/// The orchestrator state every module codegen job reads.
pub(super) struct ModuleJobEnv<'a> {
    pub(super) args: &'a CompileArgs,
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
    pub(super) unit_store: &'a Option<perry_codegen::unit_cache::UnitStore>,
}

/// What identifies a module's object, and what the pre-pass learns of the
/// module, next to the options of its lowering.
pub(super) struct ModuleIdentity {
    /// `hir_hash` with the program's settings the object depends on and no
    /// option holds.
    pub(super) object_hash: u64,
    hir_hash: u64,
    /// The hash leaves source positions out, but not which nodes share one:
    /// what the module asks the program about a site names the site by its
    /// place, and that has to be the same site in every module of this key.
    pub(super) places: std::sync::Arc<perry_hir::stable_hash::Places>,
}

impl ModuleIdentity {
    pub(super) fn of(
        ctx: &CompilationContext,
        path: &Path,
        hir: &perry_hir::Module,
        opts: &perry_codegen::CompileOptions,
    ) -> Self {
        use std::hash::{Hash, Hasher};
        let super::super::pass_results::Identity {
            hash: hir_hash,
            places,
        } = ctx.final_identities.of(path, hir);
        let mut object_hash = super::super::defines::object_hash(hir_hash, &ctx.expression_defines);
        // A verification build writes the positions themselves into its checks.
        if opts.program_facts.verification_sites.is_some() {
            let mut hasher = std::hash::DefaultHasher::new();
            (object_hash, places.positions()).hash(&mut hasher);
            object_hash = hasher.finish();
        }
        // `--source-root` also changes the path keys codegen interns for
        // dynamic imports and workers, which the HIR hash does not see.
        if let Some(remap) = perry_hir::source_remap::fingerprint() {
            let mut hasher = std::hash::DefaultHasher::new();
            object_hash.hash(&mut hasher);
            remap.hash(&mut hasher);
            object_hash = hasher.finish();
        }
        Self {
            object_hash,
            hir_hash,
            places,
        }
    }
}

pub(super) fn compile_module_job(
    env: &ModuleJobEnv<'_>,
    path: &Path,
    owned_hir: perry_hir::Module,
    opts: Result<perry_codegen::CompileOptions, String>,
) -> Result<NativeObjectArtifact, String> {
    let ModuleJobEnv {
        args,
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
        unit_store,
    } = *env;
    let hir_module = &owned_hir;
    let module_name = hir_module.name.clone();
    let _completion = ModuleCodegenCompletion {
        completed: codegen_modules_completed,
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
    let mut opts = opts?;
    super::super::object_cache::drop_unread_app_identity(&mut opts, hir_module);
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
    let (cache_key, hir_hash_for_diag, places) = if object_cache.is_enabled() {
        let ModuleIdentity {
            object_hash,
            hir_hash,
            places,
        } = ModuleIdentity::of(ctx, path, hir_module, &opts);
        (
            Some(compute_object_cache_key(
                ctx.object_env(),
                &opts,
                object_hash,
                perry_version,
            )),
            Some(hir_hash),
            places,
        )
    } else {
        (None, None, std::sync::Arc::default())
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

    let check_slice = super::super::object_cache::check_key_slice();
    let mut told_the_same = None;
    let kept_entries = ctx.pass_results.as_deref().map(|kept| &kept.cache_entries);
    let told = cache_key
        .map(|k| object_cache.lookup_told(kept_entries, path, k, &opts, &places))
        .transpose()
        .map_err(|error| error.to_string())?
        .flatten();
    if let Some((entry, (cached_path, ffi_symbols, seeds))) = told {
        if check_slice {
            told_the_same = Some((entry, cached_path));
        } else {
            let key = entry.key;
            dev_session::note_units(ctx, path, entry.units());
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
            check_module_providers(program_providers, &hir_module.name, &cached_symbols)?;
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
    let read_log = perry_codegen::read_log::ReadLog::new(places);
    let logged = perry_codegen::read_log::enter(cache_key.map(|_| read_log.clone()));
    let module_store = unit_store
        .as_ref()
        .map(|store| store.for_module(&module_name));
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
        let _store = perry_codegen::unit_cache::enter(module_store.clone());
        perry_codegen::compile_module_owned(owned_hir, opts)
    };
    drop(logged);
    let module_static_seeds = perry_codegen::take_module_static_seeds();
    let object_code = compiled.map_err(|e| {
        perry_codegen::ext_registry::take_module_capture();
        format!(
            "Error compiling module '{}' ({}) with --backend llvm: {:#}",
            module_name,
            crate::cli::paths::plain_paths(&path.to_string_lossy()),
            e
        )
    })?;
    let entry = super::super::object_cache::ToldEntry::new(
        cache_key.unwrap_or_default(),
        module_store.map(|store| store.units()).unwrap_or_default(),
        read_log.reads(),
    );
    dev_session::note_units(ctx, path, entry.units());
    if let Some((stored, path)) = &told_the_same {
        stored.check(&entry, path, &object_code, &module_name)?;
        if std::env::var("PERRY_DEV_VERBOSE").as_deref() == Ok("1") {
            eprintln!("  • key slice checked: {module_name}");
        }
    }
    let reduced_key = cache_key;
    let cache_key = cache_key.map(|_| entry.key);
    let emitted_ffi_symbols = perry_codegen::ext_registry::take_module_capture();
    check_module_providers(program_providers, &module_name, &emitted_ffi_symbols)?;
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
            .inspect(|_| object_cache.remember(reduced_key.unwrap_or_default(), &entry))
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

/// When the phase lines last said how many modules are done.
static SAID: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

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
        if perry_codegen::phase_lines() {
            // The one module of a program says itself that it is done.
            let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
            let lately =
                said.unwrap_or(self.started).elapsed() < std::time::Duration::from_secs(10);
            if self.total == 1 || (done != self.total && lately) {
                return;
            }
            *said = (done != self.total).then(Instant::now);
        } else {
            let report_step = (self.total / 20).max(1);
            if done != self.total && !done.is_multiple_of(report_step) {
                return;
            }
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

/// Design §4.4: a module's emitted registry symbols (or a cached object's
/// manifest) must name only providers the HIR pass put in the link set.
fn check_module_providers(
    providers: &perry_codegen::ext_registry::ProviderSet,
    module: &str,
    symbols: &[&str],
) -> Result<(), String> {
    perry_codegen::ext_registry::check_emitted_providers(providers, module, symbols.iter().copied())
}

fn validate_module_ffi_symbols(
    routing: &perry_codegen::NativeRouting,
    module: &str,
    source: &str,
    symbols: &[&str],
) -> Result<(), String> {
    routing
        .validate_ffi_symbols(symbols.iter().copied())
        .map_err(|error| {
            format!("{source} module '{module}' has no provider for a native symbol:\n{error}")
        })
}

/// The input of a module's codegen job, which takes it out.
pub(super) type ModuleInput = std::sync::Mutex<
    Option<(
        perry_hir::Module,
        Result<perry_codegen::CompileOptions, String>,
    )>,
>;

/// The order and the limits of the codegen jobs.
pub(super) struct JobSchedule<'a> {
    pub(super) module_pool: &'a rayon::ThreadPool,
    pub(super) module_jobs: usize,
    pub(super) codegen_budget: &'a std::sync::Arc<perry_codegen::workers::CodegenBudget>,
    pub(super) module_start_order: &'a [usize],
    pub(super) module_memory_estimates: &'a [u64],
}

/// Runs every module's codegen job on the pool, largest estimate first, and
/// returns one result per module in `codegen_modules` order.
pub(super) fn run_all(
    schedule: JobSchedule<'_>,
    codegen_modules: &[PathBuf],
    module_inputs: &[ModuleInput],
    slice_shape_ids: &(impl Fn(&PathBuf, &mut perry_codegen::CompileOptions) + Sync),
    compile_module_job: &(
         impl Fn(
        &PathBuf,
        perry_hir::Module,
        Result<perry_codegen::CompileOptions, String>,
    ) -> Result<NativeObjectArtifact, String>
         + Sync
     ),
) -> Vec<Result<NativeObjectArtifact, String>> {
    let JobSchedule {
        module_pool,
        module_jobs,
        codegen_budget,
        module_start_order,
        module_memory_estimates,
    } = schedule;
    let compile_results: Vec<Result<NativeObjectArtifact, String>> =
        super::super::module_schedule::run_module_jobs(
            module_pool,
            module_jobs,
            codegen_budget,
            module_start_order,
            module_memory_estimates,
            |index, charge| {
                let path = &codegen_modules[index];
                let (hir_module, mut opts) = module_inputs[index]
                    .lock()
                    .expect("module input poisoned")
                    .take()
                    .expect("module job runs exactly once");
                if let Ok(opts) = &mut opts {
                    slice_shape_ids(path, opts);
                }
                let module_name = hir_module.name.clone();
                let callable_count = module_codegen_callable_count(&hir_module);
                let memory_trace = perry_codegen::workers::memory_trace_enabled();
                let resident_before = if memory_trace {
                    perry_codegen::workers::reset_peak_resident();
                    perry_codegen::workers::resident_bytes()
                } else {
                    None
                };
                let started = Instant::now();
                let result = perry_codegen::workers::with_budget(codegen_budget, charge, || {
                    crate::compile_line::module_job(index, || {
                        compile_module_job(path, hir_module, opts)
                    })
                });
                if std::env::var("PERRY_CODEGEN_UNIT_TIMINGS").is_ok() || memory_trace {
                    let mib = |bytes: u64| bytes as f64 / 1_048_576.0;
                    let peak = resident_before
                        .zip(perry_codegen::workers::resident_bytes())
                        .map(|((rss, _), (_, hwm))| {
                            format!(
                                "; resident {:.0} MiB before, peak +{:.0} MiB",
                                mib(rss),
                                mib(hwm.saturating_sub(rss))
                            )
                        })
                        .unwrap_or_default();
                    let outcome = if result.is_ok() { "finished" } else { "FAILED" };
                    eprintln!(
                        "[perry] codegen: module job {} {outcome} in {:.2}s (source {} bytes, {} callables, estimate {:.0} MiB{peak})",
                        module_name,
                        started.elapsed().as_secs_f64(),
                        fs::metadata(path).map(|m| m.len()).unwrap_or(0),
                        callable_count,
                        mib(module_memory_estimates[index]),
                    );
                }
                result
            },
        );
    compile_results
}

#[cfg(test)]
mod native_symbol_admission_tests {
    use super::validate_module_ffi_symbols;
    use perry_codegen::{NativeProvider, NativeRouting};

    fn disabled_http() -> NativeRouting {
        NativeRouting::new([
            (
                "http".into(),
                NativeProvider::Bundled("perry_ext_http".into()),
            ),
            (
                "https".into(),
                NativeProvider::Bundled("perry_ext_http".into()),
            ),
            (
                "http2".into(),
                NativeProvider::Bundled("perry_ext_http".into()),
            ),
        ])
    }

    #[test]
    fn fresh_capture_and_warm_cache_manifest_apply_the_same_symbol_admission() {
        let routing = disabled_http();
        let fresh =
            validate_module_ffi_symbols(&routing, "entry.ts", "compiled", &["js_bun_serve"])
                .expect_err("fresh capture must reject the unavailable wrapper symbol");
        assert!(fresh.contains("js_bun_serve") && fresh.contains("perry_ext_http"));

        // Exercise the same sidecar read used by the object-cache hit path.
        let root = tempfile::tempdir().unwrap();
        let cache = crate::commands::compile::ObjectCache::new(root.path(), "test-target", true);
        let key = 0x1215_6001;
        cache.store_ffi_manifest(key, &["js_bun_serve"]);
        cache.store_static_seeds(key, &[]);
        cache
            .store_and_get_path(key, b"cached object")
            .expect("write cache object");
        let (_, cached_symbols, _) = cache
            .lookup_path_with_ffi(key)
            .expect("complete object cache entry");
        let cached_refs: Vec<&str> = cached_symbols.iter().map(String::as_str).collect();
        let warm = validate_module_ffi_symbols(&routing, "entry.ts", "cached", &cached_refs)
            .expect_err("warm cache manifest must reject the unavailable wrapper symbol");
        assert!(warm.contains("js_bun_serve") && warm.contains("perry_ext_http"));

        assert!(
            validate_module_ffi_symbols(
                &routing,
                "entry.ts",
                "compiled",
                &["js_array_push_f64", "unknown_symbol"],
            )
            .is_ok()
        );
    }
}
