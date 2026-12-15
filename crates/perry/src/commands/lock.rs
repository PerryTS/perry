//! `perry lock` subcommand — #498.
//!
//! User-facing CLI for the lockfile that `perry compile` writes /
//! verifies as a side effect. Three flows:
//!
//! - **`perry lock`** — verify-and-write the lockfile (default mode).
//! - **`perry lock --update <pkg>...`** — refresh the named
//!   package(s) after a deliberate upgrade.
//! - **`perry lock --frozen`** — CI gate. Refuses to write the
//!   lockfile; missing AND mismatched entries both fail.

use anyhow::Result;
use clap::Args;
use std::path::PathBuf;

use crate::commands::perry_lock::LockMode;

#[derive(Args, Debug)]
pub struct LockArgs {
    /// Project root containing `package.json` (and where `perry.lock`
    /// will be created / verified). Defaults to the current
    /// directory.
    #[arg(long, default_value = ".")]
    pub project_root: PathBuf,

    /// Entry file (.ts). Reserved for a future extension that walks
    /// the import graph instead of `node_modules/*`; currently the
    /// lock subcommand discovers archives by scanning every
    /// `perry.nativeLibrary`-declaring package directly under
    /// `node_modules`.
    #[arg(long)]
    pub input: Option<PathBuf>,

    /// Compilation target - must match what the build uses, since
    /// the archive set is target-dependent (per-arch prebuilts).
    /// Defaults to native host target.
    #[arg(long)]
    pub target: Option<String>,

    /// The WASI preview of `--target wasi`, as for `perry compile`: `2`
    /// (default) or `1`.
    #[arg(long, value_name = "1|2", value_parser = ["1", "2"])]
    pub wasi_preview: Option<String>,

    /// `--update <pkg>` - refresh the SHA-256 hash for `<pkg>` in
    /// `perry.lock` even if it currently mismatches. Repeat to
    /// refresh multiple packages. Run after a deliberate dep
    /// upgrade.
    #[arg(long, value_name = "PKG")]
    pub update: Vec<String>,

    /// `--update-all` - opt every mismatched package into the
    /// refresh. Equivalent to `--update` for every package at once.
    #[arg(long)]
    pub update_all: bool,

    /// `--frozen` - verification-only mode for CI. Refuses to write
    /// `perry.lock`. Missing AND mismatched entries both fail.
    #[arg(long, conflicts_with = "update", conflicts_with = "update_all")]
    pub frozen: bool,
}

impl LockArgs {
    /// Materialize the [`LockMode`] this invocation requests.
    pub fn mode(&self) -> LockMode {
        if self.frozen {
            LockMode::Frozen
        } else if self.update_all || !self.update.is_empty() {
            let pkgs = if self.update_all {
                Vec::new()
            } else {
                self.update.clone()
            };
            LockMode::Update(pkgs)
        } else {
            LockMode::Default
        }
    }
}

/// The archives of the target `--target` and `--wasi-preview` resolve to, which
/// is what the build links; `collect` receives the resolved name, never the typed one.
fn scan_archives(
    args: &LockArgs,
    format: crate::OutputFormat,
    collect: impl FnOnce(
        &std::path::Path,
        Option<&std::path::Path>,
        Option<&str>,
        crate::OutputFormat,
    ) -> Result<Vec<crate::commands::perry_lock::ArchiveEntry>>,
) -> Result<Vec<crate::commands::perry_lock::ArchiveEntry>> {
    let target = crate::commands::compile::resolve_wasi_target(
        args.target.clone(),
        args.wasi_preview.as_deref(),
    )?;
    collect(
        &args.project_root,
        args.input.as_deref(),
        target.as_deref(),
        format,
    )
}

/// Entry point for `perry lock`. Discovers every prebuilt archive
/// the project would consume at link time and runs the lock
/// verify/write pass in the requested mode.
pub fn run(args: LockArgs, format: crate::OutputFormat, _use_color: bool) -> Result<()> {
    let mode = args.mode();
    let archives = scan_archives(
        &args,
        format,
        crate::commands::compile::collect_native_archives_for_lock,
    )?;

    // Canonicalize project root so the lockfile lives next to
    // package.json regardless of how `--project-root` was spelled.
    let project_root_canonical = args
        .project_root
        .canonicalize()
        .unwrap_or(args.project_root.clone());
    let lock =
        crate::commands::perry_lock::verify_or_write(&project_root_canonical, &archives, &mode)?;

    match format {
        crate::OutputFormat::Text => match &mode {
            LockMode::Frozen => {
                println!(
                    "perry.lock verified ({} package(s), {} archive(s)).",
                    lock.native_library.len(),
                    archives.len()
                );
            }
            LockMode::Update(pkgs) => {
                if pkgs.is_empty() {
                    println!("perry.lock refreshed ({} archive(s)).", archives.len());
                } else {
                    println!("perry.lock refreshed for: {}", pkgs.join(", "));
                }
            }
            LockMode::Default => {
                println!(
                    "perry.lock up to date ({} package(s), {} archive(s)).",
                    lock.native_library.len(),
                    archives.len()
                );
            }
        },
        crate::OutputFormat::Json => {
            println!(
                "{}",
                serde_json::json!({
                    "mode": match &mode {
                        LockMode::Default => "default",
                        LockMode::Update(_) => "update",
                        LockMode::Frozen => "frozen",
                    },
                    "package_count": lock.native_library.len(),
                    "archive_count": archives.len(),
                })
            );
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_prefers_frozen_when_set() {
        let args = LockArgs {
            project_root: ".".into(),
            input: None,
            target: None,
            wasi_preview: None,
            update: vec![],
            update_all: false,
            frozen: true,
        };
        assert!(matches!(args.mode(), LockMode::Frozen));
    }

    #[test]
    fn mode_update_with_packages() {
        let args = LockArgs {
            project_root: ".".into(),
            input: None,
            target: None,
            wasi_preview: None,
            update: vec!["pkg-a".into(), "pkg-b".into()],
            update_all: false,
            frozen: false,
        };
        match args.mode() {
            LockMode::Update(p) => assert_eq!(p, vec!["pkg-a".to_string(), "pkg-b".to_string()]),
            _ => panic!("expected Update"),
        }
    }

    #[test]
    fn mode_update_all_no_packages() {
        let args = LockArgs {
            project_root: ".".into(),
            input: None,
            target: None,
            wasi_preview: None,
            update: vec![],
            update_all: true,
            frozen: false,
        };
        match args.mode() {
            LockMode::Update(p) => assert!(p.is_empty()),
            _ => panic!("expected Update"),
        }
    }

    #[test]
    fn mode_default_when_nothing_set() {
        let args = LockArgs {
            project_root: ".".into(),
            input: None,
            target: None,
            wasi_preview: None,
            update: vec![],
            update_all: false,
            frozen: false,
        };
        assert!(matches!(args.mode(), LockMode::Default));
    }

    fn args(target: Option<&str>, preview: Option<&str>) -> LockArgs {
        LockArgs {
            project_root: ".".into(),
            input: None,
            target: target.map(String::from),
            wasi_preview: preview.map(String::from),
            update: vec![],
            update_all: false,
            frozen: false,
        }
    }

    fn scanned(target: Option<&str>, preview: Option<&str>) -> Result<Option<String>> {
        let seen = std::cell::RefCell::new(None);
        scan_archives(
            &args(target, preview),
            crate::OutputFormat::Text,
            |_, _, t, _| {
                *seen.borrow_mut() = Some(t.map(String::from));
                Ok(vec![])
            },
        )?;
        Ok(seen.into_inner().unwrap())
    }

    #[test]
    fn the_scan_gets_the_resolved_target_not_the_typed_one() {
        assert_eq!(
            scanned(Some("wasi"), Some("1")).unwrap().as_deref(),
            Some("wasip1")
        );
        assert_eq!(
            scanned(Some("wasi"), None).unwrap().as_deref(),
            Some("wasi")
        );
        assert_eq!(
            scanned(Some("linux"), None).unwrap().as_deref(),
            Some("linux")
        );
    }

    #[test]
    fn a_contradiction_is_refused_before_anything_is_scanned() {
        let err = scan_archives(
            &args(Some("wasm32-wasip1"), Some("2")),
            crate::OutputFormat::Text,
            |_, _, _, _| panic!("scanned"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("contradicts --wasi-preview 2"), "{err}");
        let err = scanned(Some("linux"), Some("1")).unwrap_err().to_string();
        assert!(err.contains("--wasi-preview"), "{err}");
    }
}
