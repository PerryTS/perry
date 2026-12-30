//! Verify command - submit compiled binary for runtime verification via perry-verify

use anyhow::{Context, Result, bail};
use clap::Args;
use console::style;
use perry_http_client::{Client, Form, Request};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::OutputFormat;

#[derive(Args, Debug)]
#[command(after_help = "\
Examples:
  perry verify ./app
  perry verify --attest ./app")]
pub struct VerifyArgs {
    /// The compiled program
    pub binary: PathBuf,

    /// Platform of the program
    #[arg(long, default_value = "linux-x64")]
    pub target: String,

    /// Kind of program: gui, server or cli
    #[arg(long, default_value = "server", value_name = "TYPE")]
    pub app_type: String,

    /// How the program signs users in: none, login-form, api-key or test-mode
    #[arg(
        long,
        default_value = "none",
        value_name = "KIND",
        help_heading = "Service"
    )]
    pub auth: String,

    /// Also scan this source for security problems
    #[arg(long, value_name = "PATH")]
    pub audit: Option<String>,

    /// Address of the service
    #[arg(
        long,
        default_value = "https://verify.perryts.com",
        value_name = "URL",
        help_heading = "Service"
    )]
    pub verify_url: String,

    /// Seconds between two questions to the service
    #[arg(
        long,
        default_value = "3",
        value_name = "SECONDS",
        help_heading = "Service"
    )]
    pub poll_interval: u64,

    /// Seconds to wait for the result
    #[arg(
        long,
        default_value = "300",
        value_name = "SECONDS",
        help_heading = "Service"
    )]
    pub timeout: u64,

    /// Compare with the file that --emit-attest wrote, without the network
    #[arg(long)]
    pub attest: bool,
}

// --- Response types matching perry-verify API ---

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct VerifySubmitResponse {
    #[serde(rename = "jobId")]
    pub job_id: String,
    pub status: String,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct VerifyStatusResponse {
    pub id: Option<String>,
    pub status: String,
    pub steps: Option<Vec<VerifyStep>>,
    pub screenshots: Option<Vec<serde_json::Value>>,
    pub logs: Option<String>,
    #[serde(rename = "durationMs")]
    pub duration_ms: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct VerifyStep {
    pub name: String,
    pub status: String,
    pub method: Option<String>,
    #[serde(rename = "durationMs")]
    pub duration_ms: Option<u64>,
    pub error: Option<String>,
}

/// A binary and how the verify service has to run it.
pub struct VerifyRequest<'a> {
    pub binary_path: &'a std::path::Path,
    pub target: &'a str,
    pub app_type: &'a str,
    pub auth: &'a str,
}

/// Core verify logic — reusable from publish.rs
///
/// Synchronous: submit, then sleep-and-poll. There was never anything to
/// overlap with, so it blocks the calling thread rather than a runtime's.
pub fn run_verify_check(
    request: VerifyRequest<'_>,
    verify_url: &str,
    poll_interval: u64,
    timeout: u64,
    format: OutputFormat,
) -> Result<VerifyStatusResponse> {
    let VerifyRequest {
        binary_path,
        target,
        app_type,
        auth,
    } = request;
    if !binary_path.exists() {
        bail!("Binary not found: {}", binary_path.display());
    }

    if let OutputFormat::Text = format {
        eprintln!(
            "  {} Submitting binary for verification (target: {})...",
            style("→").cyan(),
            target
        );
    }

    // Read and base64-encode the binary
    let binary_data = fs::read(binary_path)
        .with_context(|| format!("Failed to read {}", binary_path.display()))?;

    use perry_codec::base64::Engine;
    let b64 = perry_codec::base64::engine::general_purpose::STANDARD.encode(&binary_data);

    // Build config and manifest
    let config_json = serde_json::json!({
        "auth": { "strategy": auth }
    })
    .to_string();

    let manifest_json = serde_json::json!({
        "appType": app_type,
        "hasAuthGate": auth != "none",
        "entryScreen": "main"
    })
    .to_string();

    // POST multipart to /verify. The `timeout + 30` budget now covers
    // connect and response together, where reqwest timed them separately.
    let client = Client::with_timeout(std::time::Duration::from_secs(timeout + 30));

    let form = Form::new()
        .text("binary_b64", b64)
        .text("target", target)
        .text("config", config_json)
        .text("manifest", manifest_json);

    let base_url = verify_url.trim_end_matches('/');
    let submit_url = format!("{}/verify", base_url);
    let resp = client
        .post_form(&submit_url, form)
        .context("Failed to connect to verify service")?;

    if !resp.is_success() {
        let status = resp.status;
        let body = resp.text();
        bail!("Verify service returned {}: {}", status, body);
    }

    let body = resp.text();
    let submit: VerifySubmitResponse =
        serde_json::from_str(&body).context("Failed to parse verify submit response")?;

    let job_id = &submit.job_id;
    if let OutputFormat::Text = format {
        eprintln!("  {} Job submitted: {}", style("→").cyan(), job_id);
    }

    // Poll for results
    let poll_url = format!("{}/verify/{}", base_url, job_id);
    let start = std::time::Instant::now();
    let timeout_dur = std::time::Duration::from_secs(timeout);
    let poll_dur = std::time::Duration::from_secs(poll_interval);

    loop {
        if start.elapsed() > timeout_dur {
            bail!("Verification timed out after {}s", timeout);
        }

        std::thread::sleep(poll_dur);

        let resp = client
            .execute(Request::get(&poll_url))
            .context("Failed to poll verify status")?;

        if !resp.is_success() {
            continue; // Retry on transient errors
        }

        let body = resp.text();
        let status: VerifyStatusResponse =
            serde_json::from_str(&body).context("Failed to parse verify status")?;

        match status.status.as_str() {
            "passed" | "failed" | "error" => {
                if let OutputFormat::Text = format {
                    display_verify_results(&status);
                }
                return Ok(status);
            }
            "running" => {
                // Print step updates
                if let OutputFormat::Text = format
                    && let Some(ref steps) = status.steps
                {
                    for step in steps {
                        if step.status == "passed" || step.status == "failed" {
                            let icon = if step.status == "passed" {
                                style("✓").green()
                            } else {
                                style("✗").red()
                            };
                            eprintln!(
                                "    {} {} ({}ms)",
                                icon,
                                step.name,
                                step.duration_ms.unwrap_or(0)
                            );
                        }
                    }
                }
            }
            _ => {} // pending, etc — keep polling
        }
    }
}

fn display_verify_results(status: &VerifyStatusResponse) {
    eprintln!();
    let (icon, label) = match status.status.as_str() {
        "passed" => (style("✓").green(), style("Verification passed").green()),
        "failed" => (style("✗").red(), style("Verification failed").red()),
        _ => (style("!").yellow(), style("Verification error").yellow()),
    };

    eprintln!("  {} {}", icon, label);

    if let Some(ref steps) = status.steps {
        for step in steps {
            let step_icon = match step.status.as_str() {
                "passed" => style("✓").green(),
                "failed" => style("✗").red(),
                _ => style("·").dim(),
            };
            eprint!(
                "    {} {} ({}ms)",
                step_icon,
                step.name,
                step.duration_ms.unwrap_or(0)
            );
            if let Some(ref err) = step.error
                && !err.is_empty()
            {
                eprint!(" — {}", style(err).red());
            }
            eprintln!();
        }
    }

    if let Some(ref err) = status.error
        && !err.is_empty()
    {
        eprintln!("    {}", style(err).red());
    }

    if let Some(ms) = status.duration_ms {
        eprintln!("    Total: {:.1}s", ms as f64 / 1000.0);
    }

    eprintln!();
}

/// Entry point for `perry verify` command
/// #504 — local attestation verification. Reads `<binary>.attest.json`,
/// recomputes SHA-256 of the binary on disk, reports a single ok or
/// mismatch line + exit code. No network, no consent prompt.
fn run_local_attest_verify(binary: &Path, format: OutputFormat) -> Result<()> {
    let canonical = binary
        .canonicalize()
        .unwrap_or_else(|_| binary.to_path_buf());
    let manifest = super::attest::verify_against_sidecar(&canonical)?;
    match format {
        OutputFormat::Text => {
            println!(
                "✓ attestation matches: {}\n  sha256:  {}\n  size:    {} bytes\n  built:   unix-{}\n  perry:   {}\n  commit:  {}",
                canonical.display(),
                manifest.sha256,
                manifest.size,
                manifest.built_at_unix,
                manifest.perry_version,
                if manifest.commit_sha.is_empty() {
                    "<unknown>"
                } else {
                    manifest.commit_sha.as_str()
                },
            );
        }
        OutputFormat::Json => {
            println!(
                "{}",
                serde_json::json!({
                    "ok": true,
                    "binary": canonical.to_string_lossy(),
                    "manifest": manifest,
                })
            );
        }
    }
    Ok(())
}

pub fn run(args: VerifyArgs, format: OutputFormat, _use_color: bool) -> Result<()> {
    // #504: `--attest` short-circuits to local-attest mode — no
    // remote call, no beta-consent prompt.
    // Reads `<binary>.attest.json`, recomputes SHA-256 of the binary
    // on disk, reports a single ok/mismatch line + exit status.
    if args.attest {
        return run_local_attest_verify(&args.binary, format);
    }

    if !crate::commands::saved_config::check_beta_consent("verify") {
        bail!("Aborted.");
    }

    let target_hint = args.target.clone();

    // A closure rather than straight-line code so the `?` on the optional
    // audit still funnels into the one `Result` the beta-error report below
    // reads — that is all the `block_on` it replaces was doing.
    let result = (|| -> Result<()> {
        // Run audit first if requested
        if let Some(ref audit_path) = args.audit {
            let path = std::path::PathBuf::from(audit_path);
            let path = path.canonicalize().unwrap_or(path);
            super::audit::run_audit_check(
                &path,
                &args.verify_url,
                crate::commands::audit::AuditRules {
                    app_type: &args.app_type,
                    severity: "all",
                    ignore: "",
                    fail_on: "D",
                    deep_scan: false,
                },
                format,
            )?;
        }

        let result = run_verify_check(
            VerifyRequest {
                binary_path: &args.binary,
                target: &args.target,
                app_type: &args.app_type,
                auth: &args.auth,
            },
            &args.verify_url,
            args.poll_interval,
            args.timeout,
            format,
        );

        match (&result, &format) {
            (Ok(status), OutputFormat::Json) => {
                println!("{}", serde_json::to_string_pretty(status)?);
                if status.status == "failed" || status.status == "error" {
                    std::process::exit(1);
                }
                Ok(())
            }
            (Ok(status), _) => {
                if status.status == "failed" || status.status == "error" {
                    bail!("Verification {}", status.status);
                }
                Ok(())
            }
            (Err(_), OutputFormat::Json) => {
                let err_msg = result.as_ref().unwrap_err().to_string();
                println!(
                    "{}",
                    serde_json::json!({ "error": err_msg, "status": "error" })
                );
                std::process::exit(1);
            }
            (Err(e), _) => Err(anyhow::anyhow!("{}", e)),
        }
    })();

    if let Err(ref e) = result {
        crate::commands::saved_config::report_beta_error(
            "verify",
            &format!("{e:#}"),
            Some(&target_hint),
        );
    }

    result
}
