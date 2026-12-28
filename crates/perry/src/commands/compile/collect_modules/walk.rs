use std::collections::HashMap;

use super::record::{self, Stage};
use super::source_prep::{PrepSettings, SourcePrefetch, WalkSources, worker_count};
use super::*;
use perry_parser::reads::AskPath;

/// Collect all modules to compile (transitive closure of imports) in a
/// single walk.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_modules(
    entry_path: &PathBuf,
    ctx: &mut CompilationContext,
    visited: &mut HashSet<PathBuf>,
    format: OutputFormat,
    target: Option<&str>,
    class_ids: &perry_hir::ClassIds,
    skip_transforms: bool,
    progress: &VerboseProgress,
    parse_cache: Option<&mut ParseCache>,
) -> Result<()> {
    collect_modules_with_sources(
        entry_path,
        ctx,
        visited,
        format,
        target,
        class_ids,
        skip_transforms,
        progress,
        parse_cache,
        WalkSources::Keep(&mut super::source_prep::PreparedSources::default()),
    )
}

/// Collect all modules to compile (transitive closure of imports).
///
/// Worker threads prepare module sources ahead of the walk (see
/// `source_prep`); the walk itself, and everything that depends on its order,
/// runs on this thread exactly as without them. `sources` says whether the
/// walk keeps the sources it prepares for a later walk, or uses the ones an
/// earlier walk kept.
#[allow(clippy::too_many_arguments)]
pub(crate) fn collect_modules_with_sources(
    entry_path: &PathBuf,
    ctx: &mut CompilationContext,
    visited: &mut HashSet<PathBuf>,
    format: OutputFormat,
    target: Option<&str>,
    class_ids: &perry_hir::ClassIds,
    skip_transforms: bool,
    progress: &VerboseProgress,
    parse_cache: Option<&mut ParseCache>,
    mut sources: WalkSources,
) -> Result<()> {
    sources.start(ctx, target);
    record::begin_walk(ctx);
    ctx.inline_pool = Default::default();
    let workers = worker_count(ctx);
    let settings = (workers > 0)
        .then(|| PrepSettings::of(ctx, target, &sources))
        .flatten();
    let Some(settings) = settings else {
        let result = walk_modules(
            entry_path,
            ctx,
            visited,
            format,
            target,
            class_ids,
            skip_transforms,
            progress,
            parse_cache,
            None,
            &mut sources,
        );
        ctx.inline_pool = Default::default();
        return result;
    };
    let prefetch = SourcePrefetch::default();
    let stack_bytes = crate::compiler_stack_bytes();
    std::thread::scope(|scope| {
        for index in 0..workers {
            // A worker that fails to start only means less look-ahead: the
            // walk prepares any module no worker has.
            let _ = std::thread::Builder::new()
                .name(format!("perry-source-prep-{index}"))
                .stack_size(stack_bytes)
                .spawn_scoped(scope, || prefetch.work(&settings));
        }
        let result = walk_modules(
            entry_path,
            ctx,
            visited,
            format,
            target,
            class_ids,
            skip_transforms,
            progress,
            parse_cache,
            Some(&prefetch),
            &mut sources,
        );
        prefetch.finish();
        ctx.inline_pool = Default::default();
        result
    })
}

#[allow(clippy::too_many_arguments)]
fn walk_modules(
    entry_path: &PathBuf,
    ctx: &mut CompilationContext,
    visited: &mut HashSet<PathBuf>,
    format: OutputFormat,
    target: Option<&str>,
    class_ids: &perry_hir::ClassIds,
    skip_transforms: bool,
    progress: &VerboseProgress,
    mut parse_cache: Option<&mut ParseCache>,
    prefetch: Option<&SourcePrefetch>,
    sources: &mut WalkSources,
) -> Result<()> {
    // Hand every path pushed onto the walk stack to the source-prep workers,
    // in push order (the last pushed is popped first). Skips paths already
    // collected; a path collected later is released when the walk pops it.
    // So is one whose record says that no file it read has changed.
    let submit =
        |ctx: &mut CompilationContext, pushed: &[WorkFrame], visited: &HashSet<PathBuf>| {
            if let Some(prefetch) = prefetch {
                prefetch.submit(pushed.iter().filter_map(|frame| match frame {
                    WorkFrame::Enter(path) | WorkFrame::EnterWorkerUrl(path)
                        if !visited.contains(path) && !record::same_files(ctx, path) =>
                    {
                        Some(path)
                    }
                    _ => None,
                }));
            }
        };
    let entry_canonical = entry_path.ask_canonicalize()?;
    ctx.reexport_pruner.root(&entry_canonical);
    let mut states: HashMap<PathBuf, VisitState> = HashMap::new();
    let mut failed = url_address::Failed::new();
    let mut stack = vec![WorkFrame::Enter(entry_path.clone())];
    // Next.js wall 54 (part 2): a standalone `server.js` loads its page, route,
    // and turbopack chunk modules from `<entry_dir>/.next/server/**` by a path
    // computed at request time (`require(getPagePath(...))`, turbopack
    // `R.c("chunkpath")`) — never via a static `import`/`require` literal — so
    // the import walk below never reaches them and they would not be AOT
    // compiled. Seed every `.next/server/**/*.js` file as an additional root so
    // each compiles natively and self-registers under its absolute path (see
    // cjs_wrap `__perry_register_path_module`), letting the runtime
    // `require(absolutePath)` resolve it. Detected only when the entry sits next
    // to a `.next/server` directory (a Next.js standalone bundle).
    if let Some(entry_dir) = entry_path.parent() {
        let next_server_dir = entry_dir.join(".next").join("server");
        if next_server_dir.ask_is_dir() {
            let mut next_js_files = Vec::new();
            collect_js_files_recursive(&next_server_dir, &mut next_js_files);
            if !next_js_files.is_empty() {
                if matches!(format, OutputFormat::Text) {
                    println!(
                        "Next.js standalone: discovered {} runtime module(s) under {}",
                        next_js_files.len(),
                        next_server_dir.display()
                    );
                }
                // Push after the entry so the entry is processed first; order
                // among the discovered files does not matter (the walk dedups).
                for f in next_js_files {
                    stack.push(WorkFrame::Enter(f));
                }
                submit(ctx, &stack, visited);
            }
        }
    }
    if stack.len() == 1 {
        submit(ctx, &stack, visited);
    }
    loop {
        while let Some(frame) = stack.pop() {
            let (next_path, worker_url) = match frame {
                WorkFrame::Enter(next_path) => (next_path, false),
                WorkFrame::EnterWorkerUrl(next_path) => (next_path, true),
                WorkFrame::Finish(prepared) => {
                    let canonical = prepared.canonical.clone();
                    if !skip_transforms {
                        inline_pool::sync(ctx)?;
                    }
                    if !record::finish_again(ctx, &prepared, class_ids) {
                        let lowered = ctx.walk_records.is_some().then(|| {
                            // Kept for the module's record.
                            std::sync::Arc::clone(&prepared.hir_module)
                        });
                        let of = Some((Stage::Finish, canonical.as_path()));
                        ModuleWalk::run_counting(ctx, of, class_ids, |unit| {
                            collect_module_finish(
                                prepared,
                                unit,
                                visited,
                                target,
                                skip_transforms,
                                progress,
                            )
                        })?;
                        record::finished(ctx, lowered);
                    }
                    states.insert(canonical, VisitState::Done);
                    continue;
                }
            };
            let canonical = next_path
                .ask_canonicalize()
                .map_err(|e| anyhow!("Failed to canonicalize {}: {}", next_path.display(), e))?;
            // Worker/asset/standalone roots can enter outside ordinary
            // import edges. Their full namespace must remain available.
            ctx.reexport_pruner.implicit_root(&canonical);

            if matches!(
                states.get(&canonical),
                Some(VisitState::InProgress | VisitState::Done)
            ) {
                continue;
            }
            if visited.contains(&canonical) {
                states.insert(canonical, VisitState::Done);
                continue;
            }

            states.insert(canonical.clone(), VisitState::InProgress);
            visited.insert(canonical.clone());
            progress.record(ProgressSnapshot {
                stage: "collect-module",
                module_path: Some(&canonical),
                visited: Some(visited.len()),
                collected: Some(ctx.native_modules.len() + ctx.js_modules.len()),
                ..Default::default()
            });

            // A failed module's writes count too: the walk goes on after a
            // worker URL entry that does not compile.
            let again = record::enter_again(ctx, &next_path, &canonical, class_ids);
            let discovered = again.map(Ok).unwrap_or_else(|| {
                let of = Some((Stage::Enter, canonical.as_path()));
                let mut discovered = ModuleWalk::run_counting(ctx, of, class_ids, |unit| {
                    collect_module_one(
                        &next_path,
                        canonical.clone(),
                        unit,
                        visited,
                        format,
                        target,
                        progress,
                        parse_cache.as_deref_mut(),
                        prefetch,
                        sources,
                    )
                });
                if let Ok(discovered) = &mut discovered {
                    record::entered(ctx, &next_path, discovered);
                }
                discovered
            });
            let reexported = reexport_prune::activate(ctx);
            if let Some(prefetch) = prefetch {
                prefetch.release(&canonical);
            }
            let discovered = match discovered {
                Ok(discovered) => discovered,
                Err(error) if worker_url => {
                    if matches!(format, OutputFormat::Text) {
                        eprintln!(
                            "  Warning: {} is named by new URL(..., import.meta.url) \
                                     in a program that uses worker_threads, but it did not \
                                     compile, so it is not a worker entry: {error:#}",
                            canonical.display()
                        );
                    }
                    states.insert(canonical, VisitState::Done);
                    continue;
                }
                // Only an `import()` that names its file by URL may need this
                // module; `drop_unlinkable` tells when the walk is over.
                Err(error) if url_imports_seen(ctx, &stack) => {
                    states.insert(canonical.clone(), VisitState::Done);
                    failed.push((canonical, error));
                    continue;
                }
                Err(error) => return Err(error),
            };

            if let Some(prepared) = discovered.finish {
                stack.push(WorkFrame::Finish(prepared));
            } else {
                states.insert(canonical, VisitState::Done);
            }
            let pushed_from = stack.len();
            let children = discovered.children.into_iter().chain(reexported);
            stack.extend(children.map(WorkFrame::Enter));
            stack[pushed_from..].reverse();
            submit(ctx, &stack[pushed_from..], visited);
        }
        let workers = worker_url::accept_pending(ctx, visited);
        if !workers.is_empty() {
            stack.extend(workers.into_iter().rev().map(WorkFrame::EnterWorkerUrl));
            submit(ctx, &stack, visited);
            continue;
        }
        let pending = reexport_prune::settle(ctx);
        if pending.is_empty() {
            // Every CommonJS module is known: the support module they import
            // can be written, and it imports no compiled module itself.
            if let Some(support) = write_cjs_support(ctx, visited, &entry_canonical)? {
                stack.push(WorkFrame::Enter(support));
                submit(ctx, &stack, visited);
                continue;
            }
            break;
        }
        stack.extend(pending.into_iter().rev().map(WorkFrame::Enter));
        submit(ctx, &stack, visited);
    }
    worker_url::link_accepted(ctx, format);
    url_address::drop_unlinkable(ctx, &entry_canonical, failed, format)?;
    super::unresolved::report(ctx)
}

/// Whether a module collected so far, or one on the walk's stack, names a
/// compiled file by URL.
fn url_imports_seen(ctx: &CompilationContext, stack: &[WorkFrame]) -> bool {
    let waiting = stack.iter().filter_map(|frame| match frame {
        WorkFrame::Finish(prepared) => Some(&*prepared.hir_module),
        _ => None,
    });
    waiting
        .chain(ctx.native_modules.values())
        .any(|module| !url_address::url_files(module).is_empty())
}

/// Write the CommonJS support module (`cjs_wrap::support`) once the walk has
/// collected every module that imports it, and hand back its path to walk.
/// `None` when no module imports it or it is already collected.
fn write_cjs_support(
    ctx: &mut CompilationContext,
    visited: &HashSet<PathBuf>,
    entry_canonical: &std::path::Path,
) -> Result<Option<PathBuf>> {
    let Some(path) = ctx.cjs_support_path.clone() else {
        return Ok(None);
    };
    if ctx.cjs_support_keys.is_empty() {
        return Ok(None);
    }
    let entry_key = perry_hir::source_remap::baked_path_of(entry_canonical);
    let entry_is_cjs = ctx
        .cjs_support_keys
        .iter()
        .any(|k| k.as_str() == &*entry_key);
    let keys =
        super::super::init_order::cjs_load_order(ctx, entry_canonical, &ctx.cjs_support_keys);
    let source = super::super::cjs_wrap::support::source(&keys, entry_is_cjs);
    if let Some(dir) = path.parent() {
        super::super::cache_files::create_dir_all(dir)
            .map_err(|e| anyhow!("create {}: {}", dir.display(), e))?;
    }
    // Rewrite only on a change, so an unchanged graph keeps the file (and
    // the object cache keyed by it) as it was.
    super::super::cache_files::write_if_changed(&path, &source)
        .map_err(|e| anyhow!("write {}: {}", path.display(), e))?;
    perry_parser::reads::note_written(&path);
    let canonical = path.ask_canonicalize()?;
    if visited.contains(&canonical) {
        return Ok(None);
    }
    Ok(Some(path))
}

#[cfg(test)]
#[path = "cjs_order_tests.rs"]
mod cjs_order_tests;
