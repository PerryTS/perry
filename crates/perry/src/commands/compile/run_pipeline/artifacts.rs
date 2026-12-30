//! Module codegen results: failures, object writes, fingerprints and the
//! object-cache statistics.

use super::*;

/// The written module objects and their cache statistics.
pub(super) struct Artifacts {
    pub(super) failed_modules: Vec<String>,
    pub(super) object_cache_paths_reused: usize,
    pub(super) object_cache_paths_stored: usize,
    pub(super) object_temp_writes: usize,
    pub(super) object_bytes_materialized: usize,
    pub(super) obj_fingerprints: Vec<Option<String>>,
}

/// Where the module objects go: the paths to link, the paths to clean up and
/// the caches behind them.
pub(super) struct ObjectOutputs<'a> {
    pub(super) obj_cleanup_paths: &'a mut Vec<PathBuf>,
    pub(super) obj_paths: &'a mut Vec<PathBuf>,
    pub(super) object_cache: &'a ObjectCache,
    pub(super) parse_cache: &'a Option<&'a mut ParseCache>,
}

pub(super) fn collect(
    args: &CompileArgs,
    codegen_modules: &[PathBuf],
    compile_results: Vec<Result<NativeObjectArtifact, String>>,
    ctx: &CompilationContext,
    format: OutputFormat,
    outputs: ObjectOutputs<'_>,
    verbose: u8,
) -> Result<Artifacts> {
    let ObjectOutputs {
        obj_cleanup_paths,
        obj_paths,
        object_cache,
        parse_cache,
    } = outputs;
    // Tier 4.4 (v0.5.336): partition compile results, then write any retained
    // object files in parallel via rayon. No-link workers have already flushed
    // cold objects above to keep memory bounded; linking builds without an
    // object-cache path still arrive here as bytes. Errors from compilation
    // print in source order (preserved); successful writes' "Wrote ..."
    // messages print after all writes complete.
    let mut failed_modules: Vec<String> = Vec::new();
    let mut artifacts: Vec<NativeObjectArtifact> = Vec::new();
    // `run_module_jobs` returns one result per job in job order, so the
    // module of a failed job is `codegen_modules[index]`, whatever its error
    // says: a failure whose message names no module still fails that module
    // (an entry that failed this way used to link without its object).
    for (index, result) in compile_results.into_iter().enumerate() {
        match result {
            Ok(artifact) => artifacts.push(artifact),
            Err(msg) => {
                eprintln!("{}", msg);
                let name = ctx
                    .native_modules
                    .get(&codegen_modules[index])
                    .map(|module| module.name.clone())
                    .unwrap_or_else(|| codegen_modules[index].display().to_string());
                failed_modules.push(name);
            }
        }
    }

    if args.native_host.native_class_id_start.is_some()
        && artifacts.len() != ctx.native_modules.len()
    {
        anyhow::bail!("Native class image cannot admit failed or stubbed modules");
    }

    // Parallel write phase. Returns one Result per write so we can
    // bail on the first I/O error after the par_iter finishes.

    let object_cache_paths_reused = artifacts
        .iter()
        .filter(|artifact| artifact.reused_cache_path)
        .count();
    let object_cache_paths_stored = artifacts
        .iter()
        .filter(|artifact| artifact.stored_cache_path)
        .count();
    let object_temp_writes = artifacts
        .iter()
        .filter(|artifact| artifact.bytes.is_some())
        .count();
    let object_bytes_materialized: usize = artifacts
        .iter()
        .map(NativeObjectArtifact::materialized_bytes)
        .sum();

    let write_results: Vec<Result<(), (PathBuf, std::io::Error)>> = artifacts
        .par_iter()
        .filter_map(|artifact| {
            artifact.bytes.as_ref().map(|bytes| {
                fs::write(&artifact.path, bytes).map_err(|err| (artifact.path.clone(), err))
            })
        })
        .collect();

    // Bail on first write failure (I/O errors are usually disk-full /
    // permission, not per-file recoverable).
    for r in write_results {
        if let Err((path, e)) = r {
            return Err(anyhow!(
                "failed to write object file {}: {}",
                path.display(),
                e
            ));
        }
    }

    // Sequential print + obj_paths collection (output grouped, source
    // order preserved).
    let mut obj_fingerprints: Vec<Option<String>> = Vec::new();
    for artifact in artifacts {
        match format {
            OutputFormat::Text => {
                // #7167: on `--no-link` a cache hit is copied out to `-o`, so
                // the path being reported is a file this compile wrote, not
                // the cache entry. Say so — "Reused cached object" would name
                // a path the caller cannot treat as its output, and the census
                // harness's `_written_objects` (which scrapes exactly these
                // lines) would see no objects at all from a warm cache.
                let label = if artifact.reused_cache_path && !args.no_link {
                    "Reused cached object"
                } else if artifact.stored_cache_path {
                    "Stored cached object"
                } else if artifact.path.extension().and_then(|e| e.to_str()) == Some("ll") {
                    "Wrote LLVM IR"
                } else {
                    "Wrote object file"
                };
                // Linked builds can contain hundreds of implementation-level
                // object paths. The final executable is the user-facing
                // artifact; keep the per-object inventory for --verbose.
                // With --no-link the object/IR itself *is* the requested
                // output, so continue reporting it at normal verbosity.
                if verbose > 0 || args.no_link {
                    println!("{}: {}", label, artifact.path.display());
                }
            }
            OutputFormat::Json => {}
        }
        if artifact.cleanup_after_link {
            obj_cleanup_paths.push(artifact.path.clone());
        }
        obj_fingerprints.push(Some(artifact.fingerprint));
        obj_paths.push(artifact.path);
    }

    // Verbose codegen-cache stats. We print here (rather than in dev.rs
    // alongside the parse-cache line) only when `parse_cache` is `None`
    // — i.e. batch `perry compile` / `perry run` invocations. In the
    // `perry dev` hot path, `run_with_parse_cache` is called with a
    // `Some(cache)` and `dev.rs` prints both `parse cache:` and
    // `codegen cache:` lines together after we return, so printing here
    // would duplicate the codegen line. The env var matches the one
    // `perry dev` uses so a single `PERRY_DEV_VERBOSE=1` turns on cache
    // diagnostics everywhere.
    if parse_cache.is_none()
        && object_cache.is_enabled()
        && std::env::var("PERRY_DEV_VERBOSE").ok().as_deref() == Some("1")
    {
        let h = object_cache.hits();
        let m = object_cache.misses();
        let total = h + m;
        if total > 0 {
            eprintln!("  • codegen cache: {}/{} hit ({} miss)", h, total, m);
        }
    }
    Ok(Artifacts {
        failed_modules,
        object_cache_paths_reused,
        object_cache_paths_stored,
        object_temp_writes,
        object_bytes_materialized,
        obj_fingerprints,
    })
}
