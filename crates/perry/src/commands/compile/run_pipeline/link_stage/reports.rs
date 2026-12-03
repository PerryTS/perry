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
    if let Some(fmt) = opt_report_format {
        let entries = perry_codegen::opt_report::take_entries();
        let rendered = match fmt {
            OptReportFormat::Json => perry_codegen::opt_report::render_json(&entries),
            OptReportFormat::Text => perry_codegen::opt_report::render_text(&entries),
        };
        eprintln!("{rendered}");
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
