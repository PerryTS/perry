//! Post-link helpers: `strip`, attestation sidecar, binary-size
//! print, intermediate-object cleanup.
//!
//! Extracted from `compile.rs` for issue #1105 PR 3 (directory
//! split). Pure file move — no behavior change. Each helper holds a
//! verbatim copy of an inline block from `run_with_parse_cache`.

use crate::OutputFormat;
use perry_codegen::target_os_of;
use std::fs;
use std::path::{Path, PathBuf};

use super::{CompilationContext, LinkPlatform, ObjectCache};

/// What a finished executable keeps of its symbol table. The strip after the
/// link, the linker's flags and the link and build caches all go by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeptSymbolTable {
    Whole,
    /// `strip -x`.
    Exports,
    Nothing,
}

impl KeptSymbolTable {
    /// Is the output meant to hold debug data of the runtime archives? Not one
    /// that [`strip_final_binary`] is to strip; a named target is not looked
    /// into. The link cache asks before the link, so a `strip` that is missing
    /// or fails does not count: that output can keep the archives' earlier line
    /// tables, never their earlier code.
    pub(super) fn keeps_debug_data(self, target: Option<&str>) -> bool {
        target.is_some() || self == Self::Whole
    }
}

/// Strip debug symbols from the final binary (reduces size
/// significantly), unless the link has left them out (`stripped`,
/// `link::elf_linker`).
pub(super) fn strip_final_binary(
    exe_path: &Path,
    target: Option<&str>,
    kept: KeptSymbolTable,
    stripped: bool,
) -> anyhow::Result<()> {
    super::fallback_diag::emit(exe_path)?;
    if perry_codegen::verify_facts::enabled() {
        perry_codegen::verify_facts::write_manifest(exe_path)?;
    }
    // Dump only: the sites codegen read a program fact for (the file named by PERRY_FACTS_CONSUMED).
    if let Some(path) = std::env::var_os("PERRY_FACTS_CONSUMED").filter(|p| !p.is_empty()) {
        let mut text = perry_codegen::facts_consumed::take_lines().join("\n");
        text.push('\n');
        std::fs::write(path, text)?;
    }
    emit_macos_dsym(exe_path, target);
    match kept {
        KeptSymbolTable::Whole => {}
        _ if stripped => {}
        kept => strip_with("strip".as_ref(), exe_path, kept == KeptSymbolTable::Exports),
    }
    Ok(())
}

/// Whether something here reads the symbols of the linked executable before
/// they are stripped.
pub(super) fn symbols_are_read() -> bool {
    perry_codegen::fallback_diag::enabled() || perry_codegen::verify_facts::enabled()
}

/// The whole table stays in: dylib output, every cross-
/// compilation target whose host `strip` can't parse foreign object
/// formats (iOS/visionOS/tvOS/watchOS/HarmonyOS/Android), and when
/// `--debug-symbols` is given, so crash backtraces stay symbolicated.
///
/// Plugin hosts, macOS Node-API hosts and macOS programs with `@tool` methods
/// use `strip -x` to retain the symbols they export from the executable.
pub(super) fn kept_symbol_table(
    ctx: &CompilationContext,
    target: Option<&str>,
    is_dylib: bool,
) -> KeptSymbolTable {
    let platform = LinkPlatform::of(target);
    if is_dylib
        || platform.is_ios
        || platform.is_visionos
        || platform.is_tvos
        || platform.is_watchos
        || platform.is_harmonyos
        // Android and Wear OS ship a dlopen'd .so — stripping would drop the
        // no_mangle JNI/FFI symbols PerryActivity resolves at load.
        || platform.is_android
        // A PE image: a `strip` of macOS or Linux cannot read it, and the linker
        // puts debug data in a PDB, not in the image.
        || target.map_or(cfg!(windows), |t| target_os_of(t) == Some("windows"))
        || perry_hir::compile_settings::get().debug_symbols
        // #7803 tooling: keep the symbol table WITHOUT asking for DWARF.
        //
        // `--debug-symbols` does both. That coupling is a problem for an
        // intermittent bug: the symbolized build of the #7803 corpus passed 7 seeds that the plain
        // build fails at 44%, so asking for symbols changed the subject. This
        // knob skips ONLY the strip, leaving codegen byte-identical to the
        // build that reproduces, which is what makes the backtrace it yields
        // evidence about the same program.
        || std::env::var("PERRY_KEEP_SYMBOLS").is_ok()
        // A sanitizer names the functions of its report by their symbols.
        || super::native_files::sanitizer(ctx).is_some()
    {
        return KeptSymbolTable::Whole;
    }
    // Apple strip removes executable exports unless asked to preserve them.
    // ELF strip already retains dynamic exports; keeping all ELF globals
    // would add an unrelated static symbol table to the host-size budget.
    let keep_exports = ctx.needs_plugins
        || (cfg!(target_os = "macos") && (!ctx.native_addons.is_empty() || ctx.declares_tools));
    match keep_exports {
        true => KeptSymbolTable::Exports,
        false => KeptSymbolTable::Nothing,
    }
}

/// Replaces `exe` with its stripped copy once `tool` has written all of it: a
/// `strip` that works in place leaves a damaged program when the disk is full.
fn strip_with(tool: &std::ffi::OsStr, exe: &Path, keep_exports: bool) {
    // A rename would replace a link instead of the program it names.
    let exe = exe.canonicalize().unwrap_or(exe.to_path_buf());
    let mut name = std::ffi::OsString::from(".");
    name.push(exe.file_name().unwrap_or_default());
    name.push(format!(".strip.{}", std::process::id()));
    let copy = exe.with_file_name(name);
    let mut command = std::process::Command::new(tool);
    if keep_exports {
        command.arg("-x");
    }
    let done = match command.arg("-o").arg(&copy).arg(&exe).status() {
        Ok(status) if status.success() => fs::metadata(&exe)
            .and_then(|old| fs::set_permissions(&copy, old.permissions()))
            .and_then(|()| fs::rename(&copy, &exe))
            .map_err(|error| error.to_string()),
        Ok(status) => Err(status.to_string()),
        // A host without the tool keeps its symbols.
        Err(_) => return,
    };
    if let Err(why) = done {
        let _ = fs::remove_file(&copy);
        eprintln!("warning: strip failed ({why}); the program works and keeps its symbols");
    }
}

fn wants_macos_dsym(target: Option<&str>) -> bool {
    cfg!(target_os = "macos")
        && perry_hir::compile_settings::get().debug_symbols
        && target.is_none_or(|t| target_os_of(t) == Some("macos"))
}

/// Keep codegen-unit objects for `emit_macos_dsym` while the result is held.
pub(super) fn retain_unit_objects(
    args: &super::CompileArgs,
) -> Option<perry_codegen::debug_units::RetainUnitObjects> {
    // Held for `--no-link` too: its objects must stay out of the cache a linking
    // build reads.
    wants_macos_dsym(args.target.as_deref())
        .then(perry_codegen::debug_units::RetainUnitObjects::begin)
}

/// #9856: under `--debug-symbols` on a macOS host building a macOS binary,
/// gather the DWARF into `<exe>.dSYM`.
///
/// Apple's linker does not copy DWARF into the executable; it records a debug
/// map pointing at the input `.o` files, and Perry deletes those right after
/// linking (`cleanup_intermediates`). Without a dSYM, lldb — and so Xcode and
/// VS Code's CodeLLDB — finds no line table and cannot bind a breakpoint.
/// Runs before the strip decision and the cleanup, while the objects exist.
fn emit_macos_dsym(exe_path: &Path, target: Option<&str>) {
    if !wants_macos_dsym(target) {
        return;
    }
    match std::process::Command::new("dsymutil")
        .arg(exe_path)
        .status()
    {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("warning: dsymutil exited with {status}; no .dSYM emitted"),
        Err(e) => eprintln!("warning: could not run dsymutil ({e}); no .dSYM emitted"),
    }
}

/// Emit the optional profile before an app bundle is signed.
pub(super) fn emit_sandbox_sidecar(
    ctx: &CompilationContext,
    exe_path: &Path,
    format: OutputFormat,
) {
    // #506 — emit `<binary>.sandbox` next to the binary when
    // `--emit-sandbox` (or the equivalent env / package.json
    // knob) is set. macOS only for the MVP; other platforms
    // log a once-per-build note that the kernel-sandbox MVP
    // is macOS-only and the matching seccomp / AppContainer /
    // ... support lands as #506 follow-up.
    if ctx.emit_sandbox {
        #[cfg(target_os = "macos")]
        {
            match super::super::sandbox_profile::emit_macos_sandbox_profile(ctx, exe_path) {
                Ok(path) => match format {
                    OutputFormat::Text => {
                        println!("Wrote sandbox profile: {}", path.display())
                    }
                    OutputFormat::Json => {}
                },
                Err(e) => match format {
                    OutputFormat::Text => {
                        eprintln!("warning: failed to emit sandbox profile: {}", e);
                    }
                    OutputFormat::Json => {}
                },
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            // The profile is written next to the binary only on macOS.
            let _ = exe_path;
            if let OutputFormat::Text = format {
                eprintln!(
                    "note: `--emit-sandbox` is macOS-only in this MVP; Linux seccomp + Windows AppContainer support tracked under #506."
                );
            }
        }
    }
}

/// #504: emit `<binary>.attest.json` AFTER strip/codesign so the
/// captured SHA-256 matches what users will actually download.
/// Best-effort — errors log and continue.
pub(super) fn emit_attestation_sidecar(
    ctx: &CompilationContext,
    exe_path: &Path,
    format: OutputFormat,
) {
    if !ctx.emit_attest {
        return;
    }
    match crate::commands::attest::build_attestation(exe_path, &ctx.project_root) {
        Ok(manifest) => match crate::commands::attest::write_attestation(exe_path, &manifest) {
            Ok(sidecar) => {
                if let OutputFormat::Text = format {
                    println!("Wrote attestation: {}", sidecar.display())
                }
            }
            Err(e) => {
                if let OutputFormat::Text = format {
                    eprintln!("warning: failed to write attestation: {}", e)
                }
            }
        },
        Err(e) => {
            if let OutputFormat::Text = format {
                eprintln!("warning: failed to build attestation: {}", e)
            }
        }
    }
}

pub(super) fn print_binary_size(format: OutputFormat, exe_path: &Path) {
    if let OutputFormat::Text = format
        && let Ok(meta) = fs::metadata(exe_path)
    {
        let size_mb = meta.len() as f64 / 1_048_576.0;
        println!("Binary size: {:.1}MB", size_mb);
    }
}

/// Remove intermediate `.o` files unless `--keep-intermediates` was
/// passed.
pub(super) fn cleanup_intermediates(keep_intermediates: bool, obj_paths: &[PathBuf]) {
    if keep_intermediates {
        return;
    }
    for obj_path in obj_paths {
        let _ = fs::remove_file(obj_path);
    }
}

/// Bundle the object cache's hit/miss/store counters for the
/// `CompileResult` return value. `None` when the cache was disabled
/// (`--no-cache`, `PERRY_NO_CACHE=1`, or bitcode-link mode).
pub(super) fn summarize_codegen_cache_stats(
    object_cache: &ObjectCache,
) -> Option<(usize, usize, usize, usize)> {
    if !object_cache.is_enabled() {
        return None;
    }
    Some((
        object_cache.hits(),
        object_cache.misses(),
        object_cache.stores(),
        object_cache.store_errors(),
    ))
}

#[cfg(all(test, unix))]
mod tests {
    use super::strip_with;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_strip_that_fails_half_way_leaves_the_program_whole() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| {
            let path = dir.path().join(name);
            fs::write(&path, text).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let exe = file("app", "the whole program");
        let full = file("full", "#!/bin/sh\necho half > \"$2\"\nexit 1\n");
        let works = file("works", "#!/bin/sh\necho small > \"$2\"\n");
        strip_with(full.as_os_str(), &exe, false);
        assert_eq!(fs::read_to_string(&exe).unwrap(), "the whole program");
        strip_with(works.as_os_str(), &exe, false);
        assert_eq!(fs::read_to_string(&exe).unwrap(), "small\n");
        assert_eq!(
            fs::metadata(&exe).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }
}
