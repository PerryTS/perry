//! What a program that needs the stdlib is told when none lies beside the
//! runtime it links.

use super::{
    collect_library_candidates, default_stdlib_name, instrumented_hint, locate_runtime_library,
    override_dirs, rust_target_triple, stdlib_archive_name, stdlib_beside, stdlib_candidates,
};
use anyhow::{Result, anyhow};
use std::path::{Path, PathBuf};

/// Says that the stdlib is missing: a host link gets a warning and goes on
/// without it, a cross link fails ([`missing_stdlib_message`]).
pub(in crate::commands::compile) fn report_missing_stdlib(target: Option<&str>) -> Result<()> {
    let runtime = locate_runtime_library(target)?.candidate;
    let other = stdlib_elsewhere(
        collect_library_candidates(&stdlib_archive_name(target), target),
        &stdlib_candidates(&runtime, &override_dirs()),
    );
    let warning = missing_stdlib_message(&runtime, other.as_deref(), target)?;
    // Compile-time evaluation links the program twice.
    perry_parser::say_once!("{warning}");
    Ok(())
}

/// The first stdlib of the search order that the link does not take because it
/// is not at one of the places `allowed` for its runtime.
pub(super) fn stdlib_elsewhere(searched: Vec<PathBuf>, allowed: &[PathBuf]) -> Option<PathBuf> {
    searched.into_iter().find(|path| {
        !allowed.contains(path)
            && (path.exists() || super::super::compressed_libs::compressed_sibling(path).exists())
    })
}

/// The warning of a host link, or the error of a cross link: the Android and
/// HarmonyOS linkers only warn about the symbols the stdlib would define, so
/// that link must not run without it.
pub(super) fn missing_stdlib_message(
    runtime: &Path,
    other: Option<&Path>,
    target: Option<&str>,
) -> Result<String> {
    use super::super::target_packages::{HOST_TRIPLE, source_build_commands};
    let name = stdlib_archive_name(target);
    let triple = rust_target_triple(target);
    let cross = triple.filter(|triple| *triple != HOST_TRIPLE);
    let mut places = format!(
        "Runtime used:    {}\nStdlib expected: {}",
        runtime.display(),
        stdlib_beside(runtime).display(),
    );
    if let Some(other) = other {
        places.push_str(&format!(
            "\nStdlib not used: {} (not beside the runtime, so taken to be from another build)",
            other.display()
        ));
    }
    let fix = format!(
        "Build both together, or set PERRY_RUNTIME_DIR to a directory that holds both:\n  {}{}",
        source_build_commands(default_stdlib_name(target), triple),
        instrumented_hint(),
    );
    match cross {
        Some(triple) => Err(anyhow!(
            "this program links `{name}`, which was not found beside the runtime for target `{}` ({triple}).\n{places}\n{fix}",
            target.unwrap_or_default(),
        )),
        None => Ok(format!(
            "Warning: this program needs `{name}`, but there is none beside the runtime. \
             Linking without it: the link may fail, and functions of the stdlib may do nothing.\n{places}\n{fix}"
        )),
    }
}
