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
    project_root: &Path,
) -> Result<()> {
    if let Some(session) = &typed_feedback {
        for decision in session.finish(args.typed_feedback_sites.as_deref())? {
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
    let entries = (opt_report_format.is_some() || args.emit_types.is_some())
        .then(perry_codegen::opt_report::take_entries)
        .unwrap_or_default();
    if let Some(fmt) = opt_report_format {
        let rendered = match fmt {
            OptReportFormat::Json => perry_codegen::opt_report::render_json(&entries),
            OptReportFormat::Text => perry_codegen::opt_report::render_text(&entries),
        };
        eprintln!("{rendered}");
    }
    if let Some(dir) = &args.emit_types {
        write_emitted_types(dir, project_root, &entries)?;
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
/// module's project-relative path with a JavaScript extension made TypeScript.
fn write_emitted_types(
    dir: &Path,
    project_root: &Path,
    entries: &[perry_codegen::opt_report::Entry],
) -> Result<()> {
    let modules = perry_codegen::opt_report::annotate_sources(entries);
    let mut written = 0;
    for m in &modules {
        let Some(rel) = emitted_path(&m.module) else {
            eprintln!(
                "--emit-types: skipped {} (outside the project root)",
                m.module
            );
            continue;
        };
        let out = dir.join(rel);
        // The project root is a valid `dir`, and the copy must never replace the input.
        if out.exists()
            && std::fs::canonicalize(&out).ok()
                == std::fs::canonicalize(project_root.join(&m.module)).ok()
        {
            anyhow::bail!(
                "--emit-types: {} would overwrite its own source",
                out.display()
            );
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&out, &m.source)
            .map_err(|e| anyhow::anyhow!("--emit-types: cannot write {}: {e}", out.display()))?;
        written += m.annotations;
    }
    eprintln!(
        "--emit-types: {written} annotation(s) in {} file(s) under {}",
        modules.len(),
        dir.display()
    );
    Ok(())
}

/// The output path for a module name: relative, inside the output directory,
/// with `.js`/`.mjs`/`.cjs`/`.jsx` mapped to their TypeScript spelling.
fn emitted_path(module: &str) -> Option<PathBuf> {
    let path = Path::new(module);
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
    use super::emitted_path;
    use std::path::PathBuf;

    #[test]
    fn emitted_paths_stay_inside_the_output_directory() {
        assert_eq!(emitted_path("src/a.js"), Some(PathBuf::from("src/a.ts")));
        assert_eq!(emitted_path("a.mjs"), Some(PathBuf::from("a.mts")));
        assert_eq!(emitted_path("a.ts"), Some(PathBuf::from("a.ts")));
        assert_eq!(emitted_path("../a.ts"), None);
        assert_eq!(emitted_path("/abs/a.ts"), None);
    }
}
