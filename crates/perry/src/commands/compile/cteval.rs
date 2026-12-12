//! CTEVAL (`PERRY_CTEVAL=1`), P1a: the candidate set, the runner unit and the
//! capture run.
//!
//! `start` installs the codegen collector for a plain host program (no
//! Worker, no top-level await, no `--target`, Linux x86_64). After codegen,
//! `runner_object` solves the candidate set (perry-codegen `cteval`), writes
//! `<exe>.cteval.tsv` (one verdict per module) and the runner object the link
//! adds. After the link, `run` runs the program with `PERRY_CTEVAL_OUT`: the
//! runner runs the candidate inits, images their module values and exits; the
//! summary goes to stderr, the dump to `<exe>.cteval.txt`.

use super::CompilationContext;
use anyhow::{Context, Result};
use perry_codegen::codegen::cteval::{self, Collector};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) struct Session {
    collector: Arc<Collector>,
    _scope: cteval::Scope,
}

pub(super) fn start(
    ctx: &CompilationContext,
    target: Option<&str>,
    program_has_worker: bool,
    output_is_executable: bool,
) -> Result<Option<Session>> {
    if !cteval::enabled() {
        return Ok(None);
    }
    let tla = ctx.native_modules.values().any(|m| m.has_top_level_await);
    let host = cfg!(all(target_os = "linux", target_arch = "x86_64"));
    let off = [
        (program_has_worker, "the program has a Worker"),
        (tla, "the program has top-level await"),
        (target.is_some(), "a --target build"),
        (!host, "the host is not Linux x86_64"),
        (!output_is_executable, "the output is not an executable"),
    ];
    if let Some((_, why)) = off.iter().find(|(on, _)| *on) {
        eprintln!("[cteval] off: {why}");
        return Ok(None);
    }
    let collector = Arc::new(Collector::default());
    let scope = cteval::install(Arc::clone(&collector))?;
    Ok(Some(Session {
        collector,
        _scope: scope,
    }))
}

impl Session {
    /// Solves the candidate set and writes the runner object into `dir`.
    pub(super) fn runner_object(&self, dir: &Path, exe: &Path) -> Result<PathBuf> {
        let units = self.collector.units();
        let verdicts = cteval::solve(&units, &cteval::declared);
        let order = cteval::ordered(&units, &verdicts);
        let tsv = PathBuf::from(format!("{}.cteval.tsv", exe.display()));
        let mut out = std::io::BufWriter::new(std::fs::File::create(&tsv)?);
        writeln!(out, "module\tcandidate\treason\tentries\tdeps")?;
        for v in &verdicts {
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}",
                v.prefix,
                if v.candidate { "yes" } else { "no" },
                v.reason,
                v.entries.len(),
                v.deps.join(",")
            )?;
        }
        out.flush()?;
        eprintln!(
            "[cteval] {} of {} modules are candidates (verdicts: {})",
            order.len(),
            verdicts.len(),
            tsv.display()
        );
        let bytes = cteval::runner_object(&units, &order, None)?;
        let path = dir.join("_perry_cteval_runner.o");
        std::fs::write(&path, bytes).with_context(|| format!("write {}", path.display()))?;
        Ok(path)
    }

    /// Runs the linked program to the cut and prints the image summary.
    pub(super) fn run(&self, exe: &Path) -> Result<()> {
        let out = PathBuf::from(format!("{}.cteval", exe.display()));
        let _ = std::fs::remove_file(&out);
        let started = std::time::Instant::now();
        let st = std::process::Command::new(exe)
            .env("PERRY_CTEVAL_OUT", &out)
            .stdin(std::process::Stdio::null())
            .status()
            .with_context(|| format!("run {}", exe.display()))?;
        let ms = started.elapsed().as_millis();
        if !st.success() {
            eprintln!("[cteval] runner failed ({st}) after {ms} ms: no image");
            return Ok(());
        }
        let txt = PathBuf::from(format!("{}.txt", out.display()));
        let text = std::fs::read_to_string(&txt).unwrap_or_default();
        let head = text.lines().next().unwrap_or("");
        let imaged: Vec<&str> = text
            .lines()
            .filter(|l| l.starts_with("module\t") && l.ends_with("\timaged"))
            .filter_map(|l| l.split('\t').nth(1))
            .collect();
        eprintln!(
            "[cteval] runner {ms} ms; {head}; imaged modules {}: {}",
            imaged.len(),
            imaged.join(" ")
        );
        Ok(())
    }
}
