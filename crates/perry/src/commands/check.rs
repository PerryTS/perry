//! Check command - validates TypeScript compatibility without compiling

use anyhow::{Result, anyhow};
use clap::Args;
use perry_diagnostics::{
    Diagnostic, DiagnosticCode, DiagnosticEmitter, Diagnostics, JsonEmitter, SourceCache, Span,
    TerminalEmitter,
};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use super::deps::{
    CompatibilityIssue, DependencyResolver, check_node_builtin_imports,
    compatibility_to_diagnostics, scan_project_file_for_issues, unresolved_imports_to_diagnostics,
};
use super::fix_applier::FixApplier;
use super::fixer::{Confidence, Fixer};
use super::lower_diagnostic::{lower_error_to_diagnostic, source_span};
use super::progress::{ProgressSnapshot, VerboseProgress};
use crate::OutputFormat;
use crate::cli::paths::plain_paths;

#[derive(Args, Debug)]
#[command(after_help = "\
Examples:
  perry check src/
  perry check src/ --fix")]
pub struct CheckArgs {
    /// File or directory to check
    #[arg(default_value = ".")]
    pub input: PathBuf,

    /// Also check the packages in node_modules
    #[arg(long)]
    pub check_deps: bool,

    /// Fail on warnings too
    #[arg(long)]
    pub strict: bool,

    /// Fix the problems that Perry can fix safely
    #[arg(long)]
    pub fix: bool,

    /// Show the fixes without changing files
    #[arg(long)]
    pub fix_dry_run: bool,

    /// Include fixes that Perry is less sure of
    #[arg(long)]
    pub fix_unsafe: bool,

    /// Platform to check for; only harmonyos adds checks
    #[arg(long)]
    pub target: Option<String>,
}

/// Collect all TypeScript files in a directory
fn collect_ts_files(path: &PathBuf) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();

    if path.is_file() {
        if is_checkable_ts_file(path) {
            files.push(path.clone());
        }
        return Ok(files);
    }

    for entry in WalkDir::new(path)
        .follow_links(true)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();

        // Skip node_modules
        if path.components().any(|c| c.as_os_str() == "node_modules") {
            continue;
        }

        if path.is_file() && is_checkable_ts_file(path) {
            files.push(path.to_path_buf());
        }
    }

    Ok(files)
}

/// A TypeScript source the checker should visit: `.ts`/`.mts`/`.cts`,
/// excluding declaration files (`.d.ts`/`.d.mts`/`.d.cts`).
fn is_checkable_ts_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if !matches!(ext, "ts" | "mts" | "cts") {
        return false;
    }
    let name = path.to_string_lossy();
    !(name.ends_with(".d.ts") || name.ends_with(".d.mts") || name.ends_with(".d.cts"))
}

pub fn run(args: CheckArgs, format: OutputFormat, use_color: bool, verbose: u8) -> Result<()> {
    if !args.input.exists() {
        anyhow::bail!("File not found: {}", args.input.display());
    }
    let project_root = if args.input.is_file() {
        args.input
            .parent()
            .unwrap_or(&args.input)
            .to_path_buf()
            .canonicalize()
            .unwrap_or_else(|_| args.input.clone())
    } else {
        args.input.canonicalize().unwrap_or(args.input.clone())
    };

    // A file input checks exactly that file; `project_root` (its parent)
    // still anchors project-level context. A directory input is walked.
    let collection_root = if args.input.is_file() {
        &args.input
    } else {
        &project_root
    };
    let files = collect_ts_files(collection_root)?;

    if files.is_empty() {
        match format {
            OutputFormat::Text => println!("No TypeScript files found."),
            OutputFormat::Json => {
                println!(
                    "{}",
                    serde_json::json!({
                        "success": true,
                        "files": 0,
                        "errors": 0,
                        "warnings": 0,
                    })
                );
            }
        }
        return Ok(());
    }

    if verbose > 0 || matches!(format, OutputFormat::Text) {
        match format {
            OutputFormat::Text => {
                let packages = if args.check_deps {
                    " and the packages in node_modules"
                } else {
                    ""
                };
                println!("Checking {}{packages}...", count(files.len(), "file"));
            }
            OutputFormat::Json => {}
        }
    }

    let mut source_cache = SourceCache::new();
    let mut all_diagnostics = Diagnostics::new();
    let mut checked_files = 0;
    let mut visited = HashSet::new();
    let mut dep_resolver = DependencyResolver::new(project_root.clone());
    let mut fix_applier = FixApplier::new();
    let progress = VerboseProgress::new(format, verbose);
    let min_confidence = if args.fix_unsafe {
        Confidence::Medium
    } else {
        Confidence::High
    };

    for file in &files {
        let canonical = match file.canonicalize() {
            Ok(p) => p,
            Err(_) => continue,
        };

        if visited.contains(&canonical) {
            continue;
        }
        visited.insert(canonical.clone());

        let raw = match fs::read_to_string(&canonical) {
            Ok(s) => s,
            Err(e) => {
                if verbose > 0 {
                    eprintln!("Warning: Could not read {}: {}", canonical.display(), e);
                }
                continue;
            }
        };

        // SWC counts its bytes from after the byte order mark.
        let source = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let filename = canonical.to_string_lossy().to_string();

        // Parse with diagnostics
        progress.record(ProgressSnapshot {
            stage: "check-parse",
            module_path: Some(&canonical),
            visited: Some(checked_files + 1),
            total: Some(files.len()),
            ..Default::default()
        });
        let parse_result =
            match perry_parser::parse_typescript_with_cache(source, &filename, &mut source_cache) {
                Ok(result) => result,
                Err(e) => {
                    checked_files += 1;
                    // A file that does not parse is a check FAILURE, not a file to
                    // skip. Before this, the error was printed only under `-v` and
                    // the file was dropped without touching `all_diagnostics`, so
                    // `error_count()` stayed 0 and `perry check` reported "All
                    // checks passed!" with exit 0 on syntactically invalid code —
                    // while `perry compile` correctly rejected the same file.
                    // Record it as a real diagnostic so the text summary, the JSON
                    // `success` field and the exit code all agree.
                    let file_id = source_cache.add_file(&filename, source.to_string());
                    all_diagnostics.push(lower_error_to_diagnostic(&e, file_id, &filename));
                    continue;
                }
            };

        all_diagnostics.extend(parse_result.diagnostics);

        // Run fixer analysis if --fix or --fix-dry-run is enabled
        if args.fix || args.fix_dry_run {
            let fixable_issues = Fixer::analyze(&parse_result.module, parse_result.file_id, source);
            for issue in &fixable_issues {
                fix_applier.add_issue(issue, &canonical, &raw, min_confidence);
                let span = Span::new(
                    issue.span.file_id,
                    issue.span.start.saturating_sub(1),
                    issue.span.end.saturating_sub(1),
                );

                // Add a diagnostic for each fixable issue so it shows in output
                let diag = match &issue.kind {
                    super::fixer::FixableKind::AnyType => Diagnostic::warning(
                        DiagnosticCode::AnyTypeUsage,
                        format!("{} (--fix to apply)", issue.message),
                    )
                    .with_span(span)
                    .build(),
                    super::fixer::FixableKind::TemplateLiteral => Diagnostic::warning(
                        DiagnosticCode::UnsupportedFeature,
                        format!("{} (--fix to apply)", issue.message),
                    )
                    .with_span(span)
                    .build(),
                };
                all_diagnostics.push(diag);
            }
        }

        // Extract imports from AST even before lowering (for dependency checking)
        if args.check_deps {
            extract_imports_from_ast(
                &parse_result.module,
                &canonical,
                &mut dep_resolver,
                &progress,
                checked_files + 1,
                files.len(),
            );
        }

        // Stub scan (#464): warn on imports of `perry/ui` /
        // `perry/system` / `perry/updater` symbols that the runtime
        // stubs out for the requested target. Skipped when no target
        // is specified — the host UI crate owns those symbols.
        if target_stubs_out_symbols(args.target.as_deref()) {
            scan_imports_for_stubs(
                &parse_result.module,
                parse_result.file_id,
                &mut all_diagnostics,
            );
        }

        // Scan source for dynamic patterns (eval, new Function, etc.)
        if args.check_deps {
            let issues = scan_project_file_for_issues(&canonical, source);
            for issue in issues {
                let diag = issue_to_diagnostic(&issue);
                all_diagnostics.push(diag);
            }
        }

        // Try to lower to HIR to catch more errors
        let file_id = parse_result.file_id;
        // #503: stash the source text so the dynamic-dispatch check can
        // resolve `// @perry-allow-dynamic` annotations during `perry check`
        // the same way it does during a real build.
        progress.record(ProgressSnapshot {
            stage: "check-lower",
            module_path: Some(&canonical),
            visited: Some(checked_files + 1),
            total: Some(files.len()),
            ..Default::default()
        });
        perry_hir::set_current_module_source(source.to_string());
        let lower_outcome = perry_hir::lower_module(&parse_result.module, &filename, &filename);
        perry_hir::clear_current_module_source();
        match lower_outcome {
            Ok(_hir_module) => {
                // Successfully lowered
            }
            Err(e) => {
                // If the lowering error carried a span, attach it so the
                // diagnostic emitter can print file:line:column and the
                // offending source snippet. Otherwise fall back to a
                // location-less message (but still tag it with the file_id
                // so the emitter can at least show the filename). #5249:
                // shared with the `compile` path so both front-ends render
                // lowering errors identically.
                all_diagnostics.push(lower_error_to_diagnostic(&e, file_id, &filename));
            }
        }

        checked_files += 1;
    }

    // Check dependencies if requested. #854: a `dep_issues_count` local
    // used to track errors-from-deps separately but it was never read —
    // the summary path below reads `all_diagnostics.error_count()` which
    // already folds in everything we extend into the diagnostic stream.
    if args.check_deps {
        // Check for unresolved imports
        let unresolved = dep_resolver.get_unresolved_imports();
        if !unresolved.is_empty() {
            let unresolved_diags = unresolved_imports_to_diagnostics(unresolved, &source_cache);
            all_diagnostics.extend(unresolved_diags);
        }

        // Check for Node.js built-in imports (fs, path, http, etc.)
        let builtin_diags = check_node_builtin_imports(
            dep_resolver.get_all_imports(),
            dep_resolver.get_import_locations(),
        );
        if builtin_diags.has_errors() {
            all_diagnostics.extend(builtin_diags);
        }

        // Check package compatibility
        match format {
            OutputFormat::Text => {
                if verbose > 0 {
                    println!("Checking dependency compatibility...");
                }
            }
            OutputFormat::Json => {}
        }

        match dep_resolver.check_all_dependencies(&mut source_cache) {
            Ok(packages) => {
                let pkg_count = packages.len();
                let incompatible: Vec<_> = packages.iter().filter(|p| !p.is_compatible).collect();

                if matches!(format, OutputFormat::Text) && verbose > 0 {
                    println!(
                        "Scanned {} package(s), {} fully compatible",
                        pkg_count,
                        pkg_count - incompatible.len()
                    );
                }

                let compat_diags = compatibility_to_diagnostics(&packages);
                all_diagnostics.extend(compat_diags);
            }
            Err(e) => {
                if verbose > 0 {
                    eprintln!("Warning: Could not check dependencies: {}", e);
                }
            }
        }
    }

    // Emit diagnostics
    let errors = all_diagnostics.error_count();
    let warnings = all_diagnostics.warning_count();
    let failed = errors > 0 || (args.strict && warnings > 0);

    match format {
        OutputFormat::Text => {
            let mut rendered = Vec::new();
            TerminalEmitter::new(&mut rendered, use_color)
                .emit_all(&all_diagnostics, &source_cache)?;
            eprint!("{}", plain_paths(&String::from_utf8_lossy(&rendered)));

            // The error this function returns is the summary of a failed check.
            println!();
            if !failed {
                let summary = if warnings > 0 {
                    console::style(format!("Check passed with {}", count(warnings, "warning")))
                        .yellow()
                } else {
                    console::style(format!(
                        "No problems found in {}",
                        count(checked_files, "file")
                    ))
                    .green()
                    .bold()
                };
                println!("{}", paint(summary, use_color));
                println!(
                    "{}",
                    if args.check_deps {
                        "`perry compile` can still find other problems."
                    } else {
                        "Add --check-deps to also check the packages in node_modules."
                    }
                );
                println!("`perry check` does not check types: use `npx tsc --noEmit` for that.");
            }

            // Handle fix output
            if args.fix_dry_run && fix_applier.pending_fixes() > 0 {
                println!();
                let summary = format!(
                    "--fix would fix {} in {}",
                    count(fix_applier.pending_fixes(), "problem"),
                    count(fix_applier.pending_files(), "file")
                );
                println!("{}", paint(console::style(summary).cyan(), use_color));
                println!();
                println!("{}", plain_paths(&fix_applier.dry_run()));
            } else if args.fix && fix_applier.pending_fixes() > 0 {
                let result = fix_applier.apply();
                println!();
                let summary = format!(
                    "Fixed {} in {}",
                    count(result.fixes_applied, "problem"),
                    count(result.files_modified, "file")
                );
                println!(
                    "{}",
                    paint(console::style(summary).green().bold(), use_color)
                );
                for err in &result.errors {
                    eprintln!("Error: {}", err);
                }
            }
        }
        OutputFormat::Json => {
            let mut emitter = JsonEmitter::new(std::io::stdout().lock());
            emitter.emit_all(&all_diagnostics, &source_cache)?;

            // Key `compilation_guaranteed`: the check runs only parse, HIR lowering, and
            // dependency checks, not codegen. The name is part of the JSON output contract.
            let compilation_guaranteed =
                args.check_deps && errors == 0 && (warnings == 0 || !args.strict);

            // Apply fixes if requested
            let (fixes_applied, files_modified) = if args.fix && fix_applier.pending_fixes() > 0 {
                let result = fix_applier.apply();
                (result.fixes_applied, result.files_modified)
            } else {
                (0, 0)
            };

            let summary = serde_json::json!({
                "type": "summary",
                "success": errors == 0 && (!args.strict || warnings == 0),
                "files_checked": checked_files,
                "errors": errors,
                "warnings": warnings,
                "hints": all_diagnostics.hint_count(),
                "deps_checked": args.check_deps,
                "compilation_guaranteed": compilation_guaranteed,
                "fixable_issues": fix_applier.pending_fixes(),
                "fixes_applied": fixes_applied,
                "files_modified": files_modified,
            });
            println!("{}", serde_json::to_string(&summary)?);
        }
    }

    if !failed {
        Ok(())
    } else if matches!(format, OutputFormat::Json) {
        Err(anyhow!("Check failed with errors"))
    } else if errors == 0 {
        Err(anyhow!(
            "found {}, and --strict allows none",
            count(warnings, "warning")
        ))
    } else if warnings == 0 {
        Err(anyhow!("found {}", count(errors, "error")))
    } else {
        Err(anyhow!(
            "found {} and {}",
            count(errors, "error"),
            count(warnings, "warning")
        ))
    }
}

/// Also without colors where `console` allows them but the user asked for none.
fn paint(text: console::StyledObject<String>, use_color: bool) -> String {
    if use_color {
        text.to_string()
    } else {
        text.force_styling(false).to_string()
    }
}

/// `1 file`, `2 files`.
fn count(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

/// Extract imports from AST without full HIR lowering
fn extract_imports_from_ast(
    module: &perry_parser::swc_ecma_ast::Module,
    file_path: &PathBuf,
    dep_resolver: &mut DependencyResolver,
    progress: &VerboseProgress,
    visited: usize,
    total: usize,
) {
    use perry_parser::swc_ecma_ast::{ModuleDecl, ModuleItem};

    for item in &module.body {
        match item {
            ModuleItem::ModuleDecl(decl) => match decl {
                ModuleDecl::Import(import) => {
                    // Use as_str() to get &str from the Wtf8Atom
                    let source = import.src.value.as_str().unwrap_or("");
                    progress.record(ProgressSnapshot {
                        stage: "check-resolve-import",
                        module_path: Some(file_path),
                        import_specifier: Some(source),
                        visited: Some(visited),
                        total: Some(total),
                        ..Default::default()
                    });
                    dep_resolver.record_import(source, file_path);
                }
                ModuleDecl::ExportNamed(export) => {
                    if let Some(src) = &export.src {
                        let source = src.value.as_str().unwrap_or("");
                        progress.record(ProgressSnapshot {
                            stage: "check-resolve-import",
                            module_path: Some(file_path),
                            import_specifier: Some(source),
                            visited: Some(visited),
                            total: Some(total),
                            ..Default::default()
                        });
                        dep_resolver.record_import(source, file_path);
                    }
                }
                ModuleDecl::ExportAll(export) => {
                    let source = export.src.value.as_str().unwrap_or("");
                    progress.record(ProgressSnapshot {
                        stage: "check-resolve-import",
                        module_path: Some(file_path),
                        import_specifier: Some(source),
                        visited: Some(visited),
                        total: Some(total),
                        ..Default::default()
                    });
                    dep_resolver.record_import(source, file_path);
                }
                _ => {}
            },
            ModuleItem::Stmt(stmt) => {
                // Also check for require() calls in statements
                extract_requires_from_stmt(stmt, file_path, dep_resolver);
            }
        }
    }
}

/// Extract require() calls from statements (for CommonJS compatibility)
fn extract_requires_from_stmt(
    _stmt: &perry_parser::swc_ecma_ast::Stmt,
    _file_path: &PathBuf,
    _dep_resolver: &mut DependencyResolver,
) {
    // Only ES module imports are checked; require() calls are not.
}

/// Returns true when the requested compile target stubs out
/// `perry/ui` / `perry/system` / `perry/updater` symbols at runtime —
/// currently only harmonyos. This is what gates the static stub scan
/// (#464); other targets resolve those modules to real platform UI
/// crates so a warning would be a false positive.
fn target_stubs_out_symbols(target: Option<&str>) -> bool {
    matches!(target, Some("harmonyos") | Some("harmonyos-simulator"))
}

/// Walk a parsed module's named imports against the stub list and
/// emit a `NoOpStub` warning for each one that maps to a stubbed
/// symbol on the requested target.
fn scan_imports_for_stubs(
    module: &perry_parser::swc_ecma_ast::Module,
    file_id: perry_diagnostics::FileId,
    diagnostics: &mut Diagnostics,
) {
    use perry_parser::swc_ecma_ast::{ImportSpecifier, ModuleDecl, ModuleExportName, ModuleItem};
    let stubs = perry_runtime_manifest::stubs();

    for item in &module.body {
        let ModuleItem::ModuleDecl(ModuleDecl::Import(import)) = item else {
            continue;
        };
        let source = match import.src.value.as_str() {
            Some(s) => s,
            None => continue,
        };
        // Only `perry/ui` / `perry/system` / `perry/updater` /
        // `perry/background` imports can resolve to stubbed symbols.
        // Cheap pre-filter avoids walking the manifest for every import.
        if !matches!(
            source,
            "perry/ui" | "perry/system" | "perry/updater" | "perry/background"
        ) {
            continue;
        }

        for spec in &import.specifiers {
            let (local_name, span) = match spec {
                ImportSpecifier::Named(named) => {
                    let imported_name = match &named.imported {
                        Some(ModuleExportName::Ident(id)) => id.sym.as_str(),
                        Some(ModuleExportName::Str(s)) => s.value.as_str().unwrap_or(""),
                        None => named.local.sym.as_str(),
                    };
                    (imported_name.to_string(), named.span)
                }
                // `import * as X` and `import X` (default) bring the
                // whole module — we don't know which symbols the user
                // actually calls, so skip rather than warn for every
                // entry in the module's stub list.
                ImportSpecifier::Namespace(_) | ImportSpecifier::Default(_) => continue,
            };

            for entry in &stubs {
                if entry.module != source {
                    continue;
                }
                if entry.ts_name != Some(local_name.as_str()) {
                    continue;
                }
                let issue_tag = entry
                    .issue
                    .map(|t| format!(" (tracking: {})", t))
                    .unwrap_or_default();
                let msg = format!(
                    "`{}` from `{}` is a no-op stub on this target — {}{}",
                    local_name, source, entry.reason, issue_tag,
                );
                let diag = Diagnostic::warning(DiagnosticCode::NoOpStub, msg)
                    .with_span(source_span(file_id, span))
                    .build();
                diagnostics.push(diag);
                break;
            }
        }
    }
}

/// Convert a CompatibilityIssue to a Diagnostic
fn issue_to_diagnostic(issue: &CompatibilityIssue) -> Diagnostic {
    let severity_fn = if issue.kind.severity() == "error" {
        Diagnostic::error
    } else {
        Diagnostic::warning
    };

    let location = if let Some(line) = issue.line {
        format!(" ({}:{})", issue.file.display(), line)
    } else {
        String::new()
    };

    severity_fn(issue.kind.code(), format!("{}{}", issue.message, location)).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ESM-only projects author their sources entirely in `.mts`; the
    /// checker's file discovery must see them (it matched only `.ts`, so
    /// `perry check src` reported "No TypeScript files found").
    #[test]
    fn checkable_files_include_mts_and_cts_but_not_declarations() {
        assert!(is_checkable_ts_file(Path::new("src/main.ts")));
        assert!(is_checkable_ts_file(Path::new("src/main.mts")));
        assert!(is_checkable_ts_file(Path::new("src/main.cts")));
        assert!(!is_checkable_ts_file(Path::new("src/types.d.ts")));
        assert!(!is_checkable_ts_file(Path::new("src/types.d.mts")));
        assert!(!is_checkable_ts_file(Path::new("src/types.d.cts")));
        assert!(!is_checkable_ts_file(Path::new("src/data.json")));
        assert!(!is_checkable_ts_file(Path::new("src/no_extension")));
    }

    /// Perry compiles both calls and interprets the text, so neither may fail the check.
    #[test]
    fn eval_and_new_function_are_warnings_with_their_own_codes() {
        for (source, code) in [("eval(text);", "D002"), ("new Function(text)();", "D003")] {
            let issues = scan_project_file_for_issues(Path::new("main.ts"), source);
            assert_eq!(issues.len(), 1, "{source}");
            let diagnostic = issue_to_diagnostic(&issues[0]);
            assert_eq!(diagnostic.code.as_str(), code);
            assert!(diagnostic.message.contains("Perry's interpreter"));
            let mut found = Diagnostics::new();
            found.push(diagnostic);
            assert_eq!((found.error_count(), found.warning_count()), (0, 1));
        }
    }

    /// `perry check src/main.mts` must check exactly that file; a file input must not
    /// fall back to walking its parent directory.
    #[test]
    fn file_input_collects_only_that_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let main = dir.path().join("main.mts");
        let other = dir.path().join("other.mts");
        std::fs::write(&main, "export {};\n").expect("write main.mts");
        std::fs::write(&other, "export {};\n").expect("write other.mts");

        let files = collect_ts_files(&main).expect("collect from file input");
        assert_eq!(files, vec![main.clone()], "file input yields only itself");

        let mut walked =
            collect_ts_files(&dir.path().to_path_buf()).expect("collect from directory input");
        walked.sort();
        assert_eq!(
            walked,
            vec![main, other],
            "directory input walks all sources"
        );
    }
}
