//! Audit command - scan TypeScript source for security vulnerabilities via perry-verify

use anyhow::{Context, Result, bail};
use clap::Args;
use console::style;
use perry_http_client::{Client, Form};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

use super::compile::{cache_dir_override, resolve_cache_dir};
use crate::OutputFormat;

#[derive(Args, Debug)]
pub struct AuditArgs {
    /// File or directory to scan
    #[arg(default_value = ".")]
    pub path: String,

    /// Kind of program: gui, server or cli
    #[arg(long, default_value = "server", value_name = "TYPE")]
    pub app_type: String,

    /// Lowest severity to report, such as critical or high
    #[arg(long, default_value = "all", value_name = "LEVEL")]
    pub severity: String,

    /// Rules to leave out, as a comma-separated list
    #[arg(
        long,
        default_value = "",
        value_name = "RULES",
        hide_default_value = true
    )]
    pub ignore: String,

    /// Lowest grade that passes: A, B, C or D
    #[arg(long, default_value = "D", value_name = "GRADE")]
    pub fail_on: String,

    /// Also scan with AI
    #[arg(long)]
    pub deep_scan: bool,

    /// Address of the scan service
    #[arg(
        long,
        default_value = "https://verify.perryts.com",
        value_name = "URL",
        help_heading = "Service"
    )]
    pub verify_url: String,

    /// List the Node APIs each package uses, from the last compile, and scan nothing
    #[arg(long)]
    pub sbom: bool,
}

// --- Response types matching perry-verify/src/audit/types.ts ---

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct AuditResponse {
    pub id: Option<String>,
    pub grade: String,
    pub summary: AuditSummary,
    pub findings: Vec<AuditFinding>,
    #[serde(rename = "durationMs")]
    pub duration_ms: Option<u64>,
    #[serde(rename = "deepScanFindings")]
    pub deep_scan_findings: Option<Vec<AuditFinding>>,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct AuditSummary {
    pub total: u32,
    pub critical: u32,
    pub high: u32,
    pub medium: u32,
    pub low: u32,
    #[serde(rename = "filesScanned")]
    pub files_scanned: u32,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct AuditFinding {
    pub rule: String,
    pub severity: String,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub column: Option<u32>,
    pub snippet: Option<String>,
    pub fix: Option<String>,
}

/// Collect .ts source files from a directory, skipping common non-source dirs
pub fn collect_source_files(path: &Path) -> Result<HashMap<String, String>> {
    let mut files = HashMap::new();

    if path.is_file() {
        let content = fs::read_to_string(path)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        files.insert(name, content);
        return Ok(files);
    }

    for entry in WalkDir::new(path).into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        !matches!(
            name.as_ref(),
            "node_modules" | ".git" | "dist" | "target" | ".perry" | "build" | ".next"
        )
    }) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let file_path = entry.path();
        let ext = file_path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext != "ts" && ext != "tsx" {
            continue;
        }
        let relative = file_path
            .strip_prefix(path)
            .unwrap_or(file_path)
            .to_string_lossy()
            .to_string();
        match fs::read_to_string(file_path) {
            Ok(content) => {
                files.insert(relative, content);
            }
            Err(e) => {
                eprintln!("  Warning: could not read {}: {}", file_path.display(), e);
            }
        }
    }

    Ok(files)
}

/// Grade ordering for comparison: A > A- > B > C > D > F
fn grade_rank(grade: &str) -> u8 {
    match grade.to_uppercase().as_str() {
        "A" => 6,
        "A-" => 5,
        "B" => 4,
        "C" => 3,
        "D" => 2,
        "F" => 1,
        _ => 0,
    }
}

/// Returns true if the actual grade fails to meet the threshold
pub fn grade_fails_threshold(grade: &str, threshold: &str) -> bool {
    grade_rank(grade) < grade_rank(threshold)
}

/// What the audit service looks for and what fails it.
pub struct AuditRules<'a> {
    pub app_type: &'a str,
    pub severity: &'a str,
    /// Rule names, separated by commas.
    pub ignore: &'a str,
    /// The lowest grade that passes.
    pub fail_on: &'a str,
    pub deep_scan: bool,
}

/// Core audit logic — reusable from publish.rs
///
/// Synchronous: one multipart POST that the caller has nothing to overlap
/// with, so it blocks the calling thread instead of a runtime's.
pub fn run_audit_check(
    project_dir: &Path,
    verify_url: &str,
    rules: AuditRules<'_>,
    format: OutputFormat,
) -> Result<AuditResponse> {
    let AuditRules {
        app_type,
        severity,
        ignore,
        fail_on,
        deep_scan,
    } = rules;
    let files = collect_source_files(project_dir)?;
    if files.is_empty() {
        bail!("No .ts files found in {}", project_dir.display());
    }

    if let OutputFormat::Text = format {
        eprintln!(
            "  {} Scanning {} file{}...",
            style("→").cyan(),
            files.len(),
            if files.len() == 1 { "" } else { "s" }
        );
    }

    // Build the source JSON map
    let source_json = serde_json::to_string(&files)?;

    // Build config JSON
    let config = serde_json::json!({
        "appType": app_type,
        "severity": severity,
        "ignore": if ignore.is_empty() {
            vec![]
        } else {
            ignore.split(',').map(|s| s.trim().to_string()).collect::<Vec<_>>()
        },
        "deepScan": deep_scan,
    });
    let config_json = serde_json::to_string(&config)?;

    // POST multipart to /audit. The 120 s budget now covers connect and
    // response together, where reqwest timed them separately.
    let client = Client::with_timeout(std::time::Duration::from_secs(120));

    let form = Form::new()
        .text("source", source_json)
        .text("config", config_json);

    let url = format!("{}/audit", verify_url.trim_end_matches('/'));
    let resp = client
        .post_form(&url, form)
        .context("Failed to connect to audit service")?;

    if !resp.is_success() {
        let status = resp.status;
        let body = resp.text();
        bail!("Audit service returned {}: {}", status, body);
    }

    let body = resp.text();
    let audit: AuditResponse =
        serde_json::from_str(&body).context("Failed to parse audit response")?;

    // Display results
    if let OutputFormat::Text = format {
        display_audit_results(&audit, fail_on);
    }

    // Check threshold
    if grade_fails_threshold(&audit.grade, fail_on) {
        bail!(
            "Audit grade {} does not meet minimum threshold {}. Use --skip-audit to bypass.",
            audit.grade,
            fail_on
        );
    }

    Ok(audit)
}

fn severity_style(severity: &str) -> console::StyledObject<&str> {
    match severity.to_lowercase().as_str() {
        "critical" => style(severity).red().bold(),
        "high" => style(severity).red(),
        "medium" => style(severity).yellow(),
        "low" => style(severity).dim(),
        _ => style(severity),
    }
}

fn grade_style(grade: &str) -> console::StyledObject<&str> {
    match grade {
        "A" | "A-" => style(grade).green().bold(),
        "B" => style(grade).green(),
        "C" => style(grade).yellow(),
        "D" => style(grade).red(),
        "F" => style(grade).red().bold(),
        _ => style(grade),
    }
}

fn display_audit_results(audit: &AuditResponse, fail_on: &str) {
    eprintln!();
    let pass = !grade_fails_threshold(&audit.grade, fail_on);
    let icon = if pass {
        style("✓").green()
    } else {
        style("✗").red()
    };
    eprintln!(
        "  {} Audit grade: {}  ({} finding{})",
        icon,
        grade_style(&audit.grade),
        audit.summary.total,
        if audit.summary.total == 1 { "" } else { "s" }
    );

    if audit.summary.critical > 0 {
        eprintln!(
            "    {} critical: {}",
            style("●").red().bold(),
            audit.summary.critical
        );
    }
    if audit.summary.high > 0 {
        eprintln!("    {} high: {}", style("●").red(), audit.summary.high);
    }
    if audit.summary.medium > 0 {
        eprintln!(
            "    {} medium: {}",
            style("●").yellow(),
            audit.summary.medium
        );
    }
    if audit.summary.low > 0 {
        eprintln!("    {} low: {}", style("●").dim(), audit.summary.low);
    }

    // Show findings
    for finding in &audit.findings {
        eprintln!();
        let location = match (&finding.file, finding.line) {
            (Some(f), Some(l)) => format!("{}:{}", f, l),
            (Some(f), None) => f.clone(),
            _ => String::new(),
        };
        eprintln!(
            "    [{}] {} {}",
            severity_style(&finding.severity),
            finding.message,
            style(&location).dim()
        );
        if let Some(ref snippet) = finding.snippet {
            for line in snippet.lines().take(3) {
                eprintln!("      {}", style(line).dim());
            }
        }
        if let Some(ref fix) = finding.fix {
            eprintln!("      {} {}", style("Fix:").cyan(), fix);
        }
    }

    // Show deep scan findings if present
    if let Some(ref deep) = audit.deep_scan_findings
        && !deep.is_empty()
    {
        eprintln!();
        eprintln!("  {} AI deep scan findings:", style("🔍").dim());
        for finding in deep {
            let location = match (&finding.file, finding.line) {
                (Some(f), Some(l)) => format!("{}:{}", f, l),
                (Some(f), None) => f.clone(),
                _ => String::new(),
            };
            eprintln!(
                "    [{}] {} {}",
                severity_style(&finding.severity),
                finding.message,
                style(&location).dim()
            );
        }
    }

    eprintln!();
}

/// Entry point for `perry audit` command
/// #495: print the local behavioral SBOM emitted by the last
/// `perry compile`/`perry run` into `audit.json` in the resolved cache
/// dir (default `<project>/node_modules/.cache/perry/audit.json`).
/// In Text mode, formats a per-module breakdown grouped by owning npm
/// package; in JSON mode, dumps the raw manifest. Returns a clear
/// error if the manifest doesn't exist yet (build first).
fn print_local_sbom(path_arg: &str, format: OutputFormat) -> Result<()> {
    let root = std::path::PathBuf::from(path_arg);
    let root = root.canonicalize().unwrap_or(root);
    // Walk up to find a directory whose resolved cache dir holds
    // `audit.json` — same shape `perry compile` walks up to find
    // `package.json`, so `perry audit --sbom` works from anywhere in the
    // project tree. The cache dir defaults to `node_modules/.cache/perry`
    // but honors `--cache-dir` / `PERRY_CACHE_DIR` / perry.toml
    // `[perry] cacheDir` / package.json `perry.cacheDir`, so resolve it per
    // candidate directory rather than hard-coding a name.
    let manifest_path = {
        let mut dir = root.clone();
        loop {
            let cache_dir = resolve_cache_dir(&dir, cache_dir_override(&dir).as_deref());
            let candidate = cache_dir.join("audit.json");
            if candidate.exists() {
                break Some(candidate);
            }
            if !dir.pop() {
                break None;
            }
        }
    };
    let Some(manifest_path) = manifest_path else {
        bail!(
            "no audit.json found under `{}` (looked in the resolved cache dir, default `node_modules/.cache/perry`) — run `perry compile` or `perry run` first; the manifest is written on every successful build.",
            root.display()
        );
    };
    let raw = fs::read_to_string(&manifest_path)
        .with_context(|| format!("Failed to read {}", manifest_path.display()))?;
    let manifest: perry_hir::AuditManifest = serde_json::from_str(&raw)
        .with_context(|| format!("Failed to parse {}", manifest_path.display()))?;

    match format {
        OutputFormat::Json => {
            // Pretty-print so `perry audit --sbom --format json | jq` is
            // pleasant; downstream tools that need compact output can
            // re-serialize.
            println!("{}", serde_json::to_string_pretty(&manifest)?);
        }
        OutputFormat::Text => {
            print_sbom_text(&manifest);
        }
    }
    Ok(())
}

/// Human-readable SBOM summary. Groups modules by owning package
/// (host source is reported under `<host>`), then lists each module's
/// stdlib calls as `<namespace>: method1, method2, ...`.
fn print_sbom_text(manifest: &perry_hir::AuditManifest) {
    use std::collections::BTreeMap;

    println!("Behavioral SBOM (perry audit --sbom)");
    println!("  manifest version: {}", manifest.version);
    println!("  modules: {}", manifest.modules.len());
    println!();

    // Group by package; None → host source bucket.
    let mut by_pkg: BTreeMap<Option<String>, Vec<&perry_hir::ModuleAudit>> = BTreeMap::new();
    for module in &manifest.modules {
        by_pkg
            .entry(module.package.clone())
            .or_default()
            .push(module);
    }
    for (pkg, modules) in &by_pkg {
        match pkg {
            None => println!("== <host source> =="),
            Some(name) => println!("== {} ==", name),
        }
        for module in modules {
            if module.stdlib.is_empty() {
                println!("  {} (no stdlib calls)", module.source);
                continue;
            }
            println!("  {}", module.source);
            for (ns, methods) in &module.stdlib {
                println!("    {}: {}", ns, methods.join(", "));
            }
        }
        println!();
    }
}

pub fn run(args: AuditArgs, format: OutputFormat, _use_color: bool) -> Result<()> {
    // #495: `--sbom` switches to the local behavioral-SBOM viewer — it
    // just reads a JSON file and prints it. Short-circuits before the
    // remote-scan path below.
    if args.sbom {
        return print_local_sbom(&args.path, format);
    }
    let path = std::path::PathBuf::from(&args.path);
    let path = path.canonicalize().unwrap_or(path);

    let result = run_audit_check(
        &path,
        &args.verify_url,
        AuditRules {
            app_type: &args.app_type,
            severity: &args.severity,
            ignore: &args.ignore,
            fail_on: &args.fail_on,
            deep_scan: args.deep_scan,
        },
        format,
    );

    match (&result, &format) {
        (Ok(audit), OutputFormat::Json) => {
            println!("{}", serde_json::to_string_pretty(audit)?);
            Ok(())
        }
        (Ok(_), _) => Ok(()),
        (Err(_), OutputFormat::Json) => {
            // In JSON mode, output structured error
            let err_msg = result.as_ref().unwrap_err().to_string();
            println!(
                "{}",
                serde_json::json!({ "error": err_msg, "grade": serde_json::Value::Null })
            );
            std::process::exit(1);
        }
        (Err(e), _) => Err(anyhow::anyhow!("{}", e)),
    }
}
