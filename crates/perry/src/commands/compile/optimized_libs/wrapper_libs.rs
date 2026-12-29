use std::path::PathBuf;

use crate::OutputFormat;

use super::super::rust_target_triple;

fn archive_name(
    binding: &super::super::well_known::WellKnownBinding,
    target: Option<&str>,
    instrumented: bool,
) -> String {
    let plain = super::super::well_known::ext_staticlib_filename(
        &binding.archive,
        rust_target_triple(target),
    );
    super::features::variant_archive_name_for(&plain, instrumented)
}

pub(crate) fn links_better_sqlite3(libs: &[PathBuf], target: Option<&str>) -> bool {
    let Some(binding) = super::super::well_known::lookup_well_known("better-sqlite3") else {
        return false;
    };
    [false, true].into_iter().any(|instrumented| {
        let name = archive_name(binding, target, instrumented);
        libs.iter()
            .any(|lib| lib.file_name() == Some(std::ffi::OsStr::new(&name)))
    })
}

/// #2532 / #3954 — the prebuilt `perry-ext-*` wrapper archives a program's
/// routed modules link (its `routed_modules`).
///
/// A wrapper compiled into the stdlib archive (`in_stdlib_archive`: the Node
/// builtins and bcrypt) adds no archive. The others are built with the runtime
/// and stdlib archives, in one Cargo graph, when perry is built (they are
/// workspace default members); perry
/// never builds one while compiling a program. The prebuilt stdlib carries the
/// `external-*` adapters each wrapper needs, installed by the generated
/// installer, and the link places the wrappers before the stdlib so their
/// symbols satisfy the program's objects first.
///
/// Each wrapper is located through `find_library`, which honours the
/// `PERRY_LIB_DIR` / `PERRY_RUNTIME_DIR` overrides and the exe-dir /
/// Homebrew `../lib` probes, then the triple's ext package (npm or
/// `~/.perry/ext`). A missing wrapper whose triple has an ext package is
/// fetched once (`ensure_ext_package`, opt-out `PERRY_NO_AUTO_FETCH=1`);
/// otherwise it is a broken install or an incomplete workspace build, and
/// stops the compile with what to install or build.
pub(crate) fn resolve_prebuilt_ext_libs(
    iteration_set: &std::collections::BTreeSet<String>,
    target: Option<&str>,
    format: OutputFormat,
) -> Vec<PathBuf> {
    let mut libs: Vec<PathBuf> = Vec::new();
    // Dedup by archive basename: several specifiers name one wrapper
    // (`@parcel/watcher` and its platform packages).
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for module in iteration_set {
        let Some(binding) = super::super::well_known::lookup_well_known(module) else {
            continue;
        };
        if binding.in_stdlib_archive() || !seen.insert(binding.archive.clone()) {
            continue;
        }
        let filename = archive_name(binding, target, super::instrumented_variant_requested());
        // An npm install ships the ext archives in their own package, fetched
        // the first time a compile needs one (never otherwise).
        let found = match super::super::library_search::locate_or_fetch(&filename, target) {
            Ok(found) => Some(found.link),
            Err(super::super::library_search::Missed {
                refused: Some(message),
                ..
            }) => {
                eprintln!(
                    "error: `{module}` links the prebuilt wrapper archive `{filename}`; {message}"
                );
                crate::compile_line::exit(1);
            }
            Err(_) => None,
        };
        let Some(path) = found else {
            eprintln!(
                "error: `{module}` links the prebuilt wrapper archive `{filename}`, which \
                 was not found. Install Perry's bundled libraries next to the perry binary, \
                 set PERRY_LIB_DIR, or build the workspace (`cargo build --release` builds \
                 `{}` with the runtime; `scripts/build/instr_runtime.sh` builds the \
                 instrumented `_instr` archives a compile with an instrument knob links).",
                binding.krate
            );
            crate::compile_line::exit(1);
        };
        if matches!(format, OutputFormat::Text) {
            println!(
                "  well-known: routing `{}` → {} ({})",
                module,
                path.display(),
                binding.tracking.as_deref().unwrap_or("no tracking issue")
            );
        }
        libs.push(path);
    }
    libs
}
