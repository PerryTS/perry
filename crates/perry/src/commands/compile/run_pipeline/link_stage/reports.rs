//! Reports written once codegen is done: typed feedback, explain-lowering, the
//! optimization report and the statepoint report.

use super::super::*;

pub(super) fn emit(
    args: &CompileArgs,
    explain_lowering: &Option<super::super::super::lowering_report::ExplainLoweringRun>,
    format: OutputFormat,
    opt_report_format: Option<OptReportFormat>,
    statepoint_report_format: Option<StatepointReportFormat>,
    typed_feedback: &Option<perry_codegen::typed_feedback_profile::Session>,
    ctx: &CompilationContext,
) -> Result<()> {
    if let Some(session) = &typed_feedback {
        for decision in session.finish(args.compiler.typed_feedback_sites.as_deref())? {
            eprintln!(
                "[typed-feedback-replay] {} {} site {}: {}",
                if decision.accepted {
                    "accepted"
                } else {
                    "rejected"
                },
                decision.module,
                decision
                    .site_id
                    .map(|id| id.to_string())
                    .unwrap_or_else(|| "profile".into()),
                decision.reason
            );
        }
    }

    if let Some(explain_lowering) = explain_lowering.as_ref() {
        explain_lowering.emit(format)?;
    }

    // `--opt-report` (#6952). Drained once, after every module's codegen has
    // finished, and written to stderr so it never contaminates a `--format
    // json` stdout payload or a piped program output.
    let entries = (opt_report_format.is_some() || args.compiler.emit_types.is_some())
        .then(perry_codegen::opt_report::take_entries)
        .unwrap_or_default();
    if let Some(fmt) = opt_report_format {
        let rendered = match fmt {
            OptReportFormat::Json => perry_codegen::opt_report::render_json(&entries),
            OptReportFormat::Text => perry_codegen::opt_report::render_text(&entries),
        };
        eprintln!("{rendered}");
    }
    if let Some(dir) = &args.compiler.emit_types {
        let sources: HashMap<&str, &Path> = ctx
            .native_modules
            .iter()
            .map(|(path, module)| (module.name.as_str(), path.as_path()))
            .collect();
        let inputs = ctx
            .native_modules
            .keys()
            .chain(ctx.js_modules.values().map(|m| &m.path))
            .filter_map(|p| std::fs::canonicalize(p).ok())
            .collect();
        let modules = perry_codegen::opt_report::annotate_sources(&entries);
        write_emitted_types(dir, &ctx.project_root, &sources, &inputs, &modules)?;
    }

    if let Some(fmt) = statepoint_report_format {
        let records = perry_codegen::statepoint_report::take_records();
        let rendered = match fmt {
            StatepointReportFormat::Json => perry_codegen::statepoint_report::render_json(&records),
            StatepointReportFormat::Text => perry_codegen::statepoint_report::render_text(&records),
        };
        eprintln!("{rendered}");
    }
    Ok(())
}

/// `--emit-types` (#7685): one annotated copy per module under `dir`, at the
/// source's project-relative path with a JavaScript extension made TypeScript.
/// Every destination is checked before any file is written.
fn write_emitted_types(
    dir: &Path,
    project_root: &Path,
    sources: &HashMap<&str, &Path>,
    inputs: &HashSet<PathBuf>,
    modules: &[perry_codegen::opt_report::AnnotatedModule],
) -> Result<()> {
    std::fs::create_dir_all(dir)
        .map_err(|e| anyhow!("--emit-types: cannot create {}: {e}", dir.display()))?;
    let root = std::fs::canonicalize(dir)?;
    let project_root = std::fs::canonicalize(project_root).unwrap_or_else(|_| project_root.into());
    let mut planned = Vec::new();
    for m in modules {
        let rel = sources
            .get(m.module.as_str())
            .and_then(|source| source.strip_prefix(&project_root).ok())
            .and_then(emitted_path);
        let Some(rel) = rel else {
            eprintln!(
                "--emit-types: skipped {} (outside the project root)",
                m.module
            );
            continue;
        };
        let out = root.join(rel);
        let Some(resolved) = resolve_inside(&root, &out) else {
            bail!(
                "--emit-types: {} resolves outside {}",
                out.display(),
                root.display()
            );
        };
        if resolved.as_ref().is_some_and(|r| inputs.contains(r)) {
            bail!(
                "--emit-types: {} would overwrite an input source",
                out.display()
            );
        }
        planned.push((out, m));
    }
    let mut written = 0;
    for (out, m) in &planned {
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(out, &m.source)
            .map_err(|e| anyhow!("--emit-types: cannot write {}: {e}", out.display()))?;
        written += m.annotations;
    }
    eprintln!(
        "--emit-types: {written} annotation(s) in {} file(s) under {}",
        planned.len(),
        dir.display()
    );
    Ok(())
}

/// `Some(resolved)` when the deepest existing ancestor of `out` (or `out`
/// itself, symlinks followed) lies inside `root`; the inner value is `out`'s
/// own resolved path when it exists. `None` for an escape or a dangling link.
fn resolve_inside(root: &Path, out: &Path) -> Option<Option<PathBuf>> {
    let mut at = out;
    loop {
        if at.symlink_metadata().is_ok() {
            let resolved = std::fs::canonicalize(at).ok()?;
            if !resolved.starts_with(root) {
                return None;
            }
            return Some((at == out).then_some(resolved));
        }
        at = at.parent()?;
    }
}

/// The output path for a project-relative source path: relative, inside the
/// output directory, with `.js`/`.mjs`/`.cjs`/`.jsx` mapped to TypeScript.
fn emitted_path(path: &Path) -> Option<PathBuf> {
    if !path
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let ext = match path.extension().and_then(|e| e.to_str()) {
        Some("js") => "ts",
        Some("mjs") => "mts",
        Some("cjs") => "cts",
        Some("jsx") => "tsx",
        _ => return Some(path.to_path_buf()),
    };
    Some(path.with_extension(ext))
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_codegen::opt_report::AnnotatedModule;

    #[test]
    fn emitted_paths_stay_inside_the_output_directory() {
        let p = |s: &str| emitted_path(Path::new(s));
        assert_eq!(p("src/a.js"), Some(PathBuf::from("src/a.ts")));
        assert_eq!(p("a.mjs"), Some(PathBuf::from("a.mts")));
        assert_eq!(p("a.ts"), Some(PathBuf::from("a.ts")));
        assert_eq!(p("../a.ts"), None);
        assert_eq!(p("/abs/a.ts"), None);
    }

    fn module(name: &str) -> AnnotatedModule {
        AnnotatedModule {
            module: name.into(),
            source: "let n: number = 0;\n".into(),
            annotations: 1,
        }
    }

    fn project() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.js"), "let n = 0;\n").unwrap();
        std::fs::write(root.join("src/main.ts"), "export {};\n").unwrap();
        (tmp, root)
    }

    #[test]
    fn output_is_named_by_source_path_not_module_name() {
        let (_tmp, root) = project();
        let main = root.join("src/main.js");
        let sources = HashMap::from([("src/main.js#1a2b", main.as_path())]);
        let out = root.join("typed");
        write_emitted_types(
            &out,
            &root,
            &sources,
            &HashSet::new(),
            &[module("src/main.js#1a2b")],
        )
        .unwrap();
        assert!(out.join("src/main.ts").is_file());
    }

    #[test]
    fn refuses_to_overwrite_any_input_source() {
        let (_tmp, root) = project();
        let main = root.join("src/main.js");
        let sources = HashMap::from([("src/main.js", main.as_path())]);
        let inputs = HashSet::from([main.clone(), root.join("src/main.ts")]);
        let err = write_emitted_types(&root, &root, &sources, &inputs, &[module("src/main.js")])
            .unwrap_err();
        assert!(
            err.to_string().contains("would overwrite an input"),
            "{err}"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("src/main.ts")).unwrap(),
            "export {};\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_destination_that_escapes_through_a_symlink() {
        let (_tmp, root) = project();
        let main = root.join("src/main.js");
        let sources = HashMap::from([("src/main.js", main.as_path())]);
        let out = root.join("typed");
        std::fs::create_dir_all(root.join("shared")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::os::unix::fs::symlink(root.join("shared"), out.join("src")).unwrap();
        let err = write_emitted_types(
            &out,
            &root,
            &sources,
            &HashSet::new(),
            &[module("src/main.js")],
        )
        .unwrap_err();
        assert!(err.to_string().contains("resolves outside"), "{err}");
        assert!(!root.join("shared/main.ts").exists());
    }
}
