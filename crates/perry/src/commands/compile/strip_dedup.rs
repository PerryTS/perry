//! Trim duplicate objects from a bundling staticlib via symbol-set
//! comparison.
//!
//! Extracted from `compile.rs` (Tier 2.1 of the compiler-improvement
//! plan, v0.5.333). The actual dedup logic was rewritten in v0.5.331
//! (Tier 3.1) to use evidence-based symbol-set comparison instead of
//! the v0.5.319/v0.5.320 name-pattern approach. See the
//! `strip_duplicate_objects_from_lib` doc comment for details on the
//! decision algorithm and the v0.5.320 over-prune incident.

use anyhow::Result;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{find_library, find_lld_link, find_llvm_tool, find_stdlib_library};

const FORCE_EXCLUDE_SYMBOLS: &[&str] = &["js_stdlib_init_dispatch", "js_stdlib_process_pending"];

const RUST_ALLOCATOR_SYMBOL_PARTS: &[&str] = &[
    "__rust_alloc",
    "__rust_dealloc",
    "__rust_realloc",
    "__rust_alloc_zeroed",
    "__rust_alloc_error_handler",
    "__rust_no_alloc_shim_is_unstable",
    "__rdl_alloc",
    "__rdl_dealloc",
    "__rdl_realloc",
    "__rdl_alloc_zeroed",
    "__rdl_alloc_error_handler",
];

/// The one temp directory this process uses for archive stripping, created on
/// first use and swept of *other* processes' leftovers at the same time.
///
/// #7261: the eight callers below each did
/// `create_dir_all(temp_dir()/perry_strip_<pid>)` and never removed it. The
/// `_extract` subdirectories were cleaned; the parent — holding every
/// `_<lib>_trimmed.lib` — was not, so one directory leaked per `perry compile`.
/// They accumulated at roughly 64 per two hours of ordinary activity and twice
/// took a development machine to **zero bytes free**, which surfaces as
/// unrelated build failures in every concurrent process rather than as a disk
/// error here.
///
/// Cleanup is a *startup sweep of dead PIDs* rather than an exit hook on
/// purpose: it also heals crashes, `SIGKILL` and `process::exit`, none of which
/// run destructors. A live process's directory is never touched, so concurrent
/// `perry` invocations are safe.
pub(crate) fn strip_tmp_base() -> &'static Path {
    static BASE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    static SWEEP: std::sync::Once = std::sync::Once::new();
    let base = BASE
        .get_or_init(|| std::env::temp_dir().join(format!("perry_strip_{}", std::process::id())));
    // Re-created on every call: [`StripTmpGuard`] removes the directory when a
    // compile ends, and a long-lived process (`perry dev`) compiles again.
    std::fs::create_dir_all(base).ok();
    SWEEP.call_once(sweep_dead_strip_dirs);
    base.as_path()
}

/// Removes this process's `perry_strip_<pid>` directory when a compile ends,
/// on every exit path (success, `?` error, early return).
///
/// The dead-PID sweep only heals *other* processes' leftovers, the next time
/// some `perry` runs with the same `TMPDIR`; the directory of the process that
/// just finished was never removed, so a compile with its own `TMPDIR`
/// (sandboxes, per-job temp dirs) leaked every `_<lib>_trimmed.lib` /
/// `_<lib>_nosharedeps.lib` copy (tens of MB each for `libperry_ext_http.a`).
/// Nothing in the directory is read after the link step, which finishes inside
/// the compile this guard spans.
pub(crate) struct StripTmpGuard;

impl Drop for StripTmpGuard {
    fn drop(&mut self) {
        let base = std::env::temp_dir().join(format!("perry_strip_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(base);
    }
}

/// Remove `perry_strip_<pid>` directories whose PID is no longer live.
/// Best-effort throughout; never removes this process's own directory.
fn sweep_dead_strip_dirs() {
    let tmp = std::env::temp_dir();
    let me = std::process::id();
    let Ok(entries) = std::fs::read_dir(&tmp) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(pid) = name.strip_prefix("perry_strip_") else {
            continue;
        };
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        if pid == me || pid_is_live(pid) {
            continue;
        }
        let _ = std::fs::remove_dir_all(entry.path());
    }
}

/// Is `pid` a live process? Errs toward "live" so an unexpected errno never
/// deletes a directory in use.
#[cfg(unix)]
fn pid_is_live(pid: u32) -> bool {
    // `kill()` gives special meaning to non-positive pids: 0 is our own process
    // group, -1 is *every process we may signal*, < -1 is a process group.
    // `u32::MAX as pid_t` is -1, so a naive cast turns this probe into "signal
    // everything" — which succeeds, and would report a dead directory as live.
    // A value that cannot fit a positive `pid_t` is not a pid we created.
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 performs error checking only; it delivers nothing.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return true;
    }
    // ESRCH is the only errno meaning "no such process"; EPERM means it exists
    // and is not ours. Read it via `std::io::Error` rather than a
    // platform-specific errno symbol (`__error` vs `__errno_location`).
    std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// Process liveness on Windows: a pid is live iff it appears in the current
/// process table (a Toolhelp32 snapshot). The kernel removes terminated
/// processes from the table immediately, so absence means the strip
/// directory can be reclaimed. A failed snapshot errs toward "live" so a
/// transient error never deletes a directory in use.
#[cfg(windows)]
fn pid_is_live(pid: u32) -> bool {
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: usize,
        cnt_threads: u32,
        th32_process_id_parent: u32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }
    const TH32CS_SNAPPROCESS: u32 = 0x00000002;
    const INVALID_HANDLE: isize = -1;

    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(dwFlags: u32, dwProcessId: u32) -> isize;
        fn Process32FirstW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(hObject: isize) -> i32;
    }

    let mut entry: ProcessEntry32W = unsafe { std::mem::zeroed() };
    entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE {
        return true;
    }
    let mut found = false;
    if unsafe { Process32FirstW(snapshot, &mut entry) } != 0 {
        loop {
            if entry.th32_process_id == pid {
                found = true;
                break;
            }
            if unsafe { Process32NextW(snapshot, &mut entry) } == 0 {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snapshot) };
    found
}

#[cfg(not(any(unix, windows)))]
fn pid_is_live(_pid: u32) -> bool {
    // No cheap portable probe; err toward "live" and leave the directory.
    true
}

fn force_localize_symbol(symbol: &str) -> bool {
    FORCE_EXCLUDE_SYMBOLS.contains(&symbol)
        || RUST_ALLOCATOR_SYMBOL_PARTS
            .iter()
            .any(|part| symbol.contains(part))
        || is_panic_unwind_symbol(symbol)
}

pub(super) fn find_path_tool(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// Locate an LLVM binutil, including beside Perry's resolved `lld-link`.
///
/// A prebuilt Windows installation can have LLVM under
/// `C:\Program Files\LLVM\bin` without that directory on `PATH` and without a
/// Rust toolchain installed. `find_lld_link` already knows that location, and
/// the archive tools used for COFF dedup ship in the same directory.
fn find_llvm_tool_or_beside_lld(tool: &str) -> Option<PathBuf> {
    if let Some(path) = find_llvm_tool(tool).or_else(|| find_path_tool(tool)) {
        return Some(path);
    }
    let directory = find_lld_link()?.parent()?.to_path_buf();
    let candidate = directory.join(format!("{tool}{}", std::env::consts::EXE_SUFFIX));
    candidate.is_file().then_some(candidate)
}

/// Find an LLVM tool shipped with a `nightly` rustup toolchain.
///
/// Tier-3 targets (tvOS/watchOS) build runtime/stdlib with nightly Rust via
/// `-Zbuild-std`, emitting object bitcode from nightly's bundled LLVM (e.g.
/// LLVM 22). A system `llvm-nm` / `llvm-objcopy` from an older LLVM (e.g. 18)
/// fails on that bitcode — `llvm-nm` reports zero symbols ("Unknown attribute
/// kind"), defeating the symbol-set dedup, and `llvm-objcopy` rejects
/// `--localize-symbol` on Mach-O ("option is not supported for MachO"). Prefer
/// nightly's own tool, whose LLVM matches the bytes it produced.
///
/// `$HOME` / `$RUSTUP_HOME` may both be unset (the Linux build worker runs
/// `perry compile` as a systemd subprocess whose environment carries only
/// `PATH`), so the rustup home is also derived from the `rustup`/`cargo` binary
/// on `PATH` and from well-known absolute locations.
pub(super) fn find_nightly_llvm_tool(tool: &str) -> Option<PathBuf> {
    let exe_suffix = std::env::consts::EXE_SUFFIX;
    let mut rustup_homes: Vec<PathBuf> = Vec::new();
    if let Some(rustup_home) = std::env::var_os("RUSTUP_HOME") {
        rustup_homes.push(PathBuf::from(rustup_home));
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        rustup_homes.push(PathBuf::from(home).join(".rustup"));
    }
    // `<dir>/.cargo/bin/cargo` on PATH implies the rustup home is `<dir>/.rustup`.
    for tool_name in ["rustup", "cargo"] {
        if let Some(bin) = find_path_tool(tool_name) {
            if let Some(cargo_root) = bin
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.parent())
            {
                rustup_homes.push(cargo_root.join(".rustup"));
            }
        }
    }
    for fixed in ["/root/.rustup", "/usr/local/rustup", "/opt/rust/rustup"] {
        rustup_homes.push(PathBuf::from(fixed));
    }

    let mut roots: Vec<PathBuf> = Vec::new();
    for home in rustup_homes {
        let t = home.join("toolchains");
        if !roots.contains(&t) {
            roots.push(t);
        }
    }
    for toolchains in roots {
        let Ok(dir) = std::fs::read_dir(&toolchains) else {
            continue;
        };
        for entry in dir.flatten() {
            if !entry.file_name().to_string_lossy().starts_with("nightly") {
                continue;
            }
            let rustlib = entry.path().join("lib").join("rustlib");
            if let Ok(targets) = std::fs::read_dir(&rustlib) {
                for t in targets.flatten() {
                    let candidate = t.path().join("bin").join(format!("{tool}{exe_suffix}"));
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

/// Parse `nm --defined-only` archive output into a per-member symbol map.
///
/// LLVM `--format=just-symbols` output shape:
/// ```text
/// member1.o:
/// SYM_A
/// SYM_B
///
/// member2.o:
/// SYM_C
/// ```
/// Lines ending in `:` start a member; subsequent non-empty lines are
/// symbol names. GNU `nm --format=bsd` uses the same member headers but
/// includes address/type fields before each symbol. Some nm versions wrap
/// the header as `archive.a(member.o):` — we strip the parens so the map is
/// keyed off the bare member name, matching `ar t` output.
fn parse_nm_archive_output(
    nm_stdout: &str,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let mut map: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    let mut current: Option<String> = None;
    for line in nm_stdout.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(raw) = trimmed.strip_suffix(':') {
            let member = if let (Some(open), Some(close)) = (raw.rfind('('), raw.rfind(')')) {
                if open < close {
                    raw[open + 1..close].to_string()
                } else {
                    raw.to_string()
                }
            } else {
                raw.to_string()
            };
            current = Some(member);
        } else if let Some(ref m) = current {
            map.entry(m.clone())
                .or_default()
                .insert(parse_nm_symbol_line(trimmed).to_string());
        }
    }
    map
}

fn parse_nm_symbol_line(line: &str) -> &str {
    let mut parts = line.split_whitespace();
    let first = parts.next().unwrap_or(line);
    let second = parts.next();
    if let Some(value) = second {
        if is_nm_symbol_type(value) {
            return parts.next().unwrap_or(line);
        }
    }
    if is_nm_symbol_type(first) {
        return second.unwrap_or(line);
    }
    line
}

fn is_nm_symbol_type(value: &str) -> bool {
    value.len() == 1 && value.as_bytes()[0].is_ascii_alphabetic()
}

/// Run `nm --defined-only` on an archive and parse the output into a
/// per-member symbol map. Returns `None` if the nm invocation fails so callers
/// can fall back to the legacy name-pattern path.
fn collect_archive_symbols_by_member(
    llvm_nm: &Path,
    archive: &Path,
) -> Option<std::collections::HashMap<String, std::collections::HashSet<String>>> {
    let out = nm_command(llvm_nm)
        .arg("--defined-only")
        .arg("--format=bsd")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let parsed = parse_nm_archive_output(&String::from_utf8_lossy(&out.stdout));
    if !parsed.is_empty() {
        return Some(parsed);
    }

    let out = nm_command(llvm_nm)
        .arg("--defined-only")
        .arg("--format=just-symbols")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_nm_archive_output(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

/// Per-member map of *externally-defined* symbols only — the per-member
/// analogue of [`collect_archive_global_symbols_flat`]. Used to compute a
/// member's surviving-export keep-list for `--keep-global-symbols` (#8455).
fn collect_archive_global_symbols_by_member(
    llvm_nm: &Path,
    archive: &Path,
) -> Option<std::collections::HashMap<String, std::collections::HashSet<String>>> {
    let out = nm_command(llvm_nm)
        .arg("--defined-only")
        .arg("--extern-only")
        .arg("--format=bsd")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_nm_archive_output(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

fn parse_nm_archive_map(
    stdout: &str,
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let mut in_map = false;
    let mut by_member: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed == "Archive map" {
            in_map = true;
            continue;
        }
        if !in_map {
            continue;
        }
        if trimmed.is_empty() {
            break;
        }
        // Symbol names never contain spaces; the member path after the FIRST
        // " in " may (so split from the left).
        if let Some((symbol, member)) = trimmed.split_once(" in ") {
            by_member
                .entry(member.to_string())
                .or_default()
                .insert(symbol.to_string());
        }
    }
    by_member
}

/// Per-member symbols the archive index says the linker can actually load.
/// Falls back to the members' extern-defined symbols only when the archive has
/// no index at all, matching [`collect_archive_global_symbols_flat`]'s legacy
/// behavior for index-less COFF/ELF archives.
fn collect_archive_provided_symbols_by_member(
    llvm_nm: &Path,
    archive: &Path,
) -> Option<std::collections::HashMap<String, std::collections::HashSet<String>>> {
    let out = nm_command(llvm_nm)
        .arg("--print-armap")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let indexed = parse_nm_archive_map(&String::from_utf8_lossy(&out.stdout));
    if !indexed.is_empty() {
        return Some(indexed);
    }
    collect_archive_global_symbols_by_member(llvm_nm, archive)
}

/// Flat union of every symbol defined anywhere in the archive.
fn collect_archive_symbols_flat(
    llvm_nm: &Path,
    archive: &Path,
) -> std::collections::HashSet<String> {
    collect_archive_symbols_by_member(llvm_nm, archive)
        .map(|by_member| by_member.into_values().flatten().collect())
        .unwrap_or_default()
}

/// Flat union of every symbol the archive can actually PROVIDE to the linker.
/// Distinct from [`collect_archive_symbols_flat`], which includes local
/// definitions: a local definition cannot satisfy a cross-object reference,
/// so callers deciding "can this reference resolve from that archive
/// instead?" must use this variant.
///
/// #8455: read from the archive's symbol INDEX (armap), not the members'
/// symbol tables — the linker selects archive members exclusively via the
/// index, so the index is the ground truth for resolvability. The two are
/// known to diverge: a thin-LTO build internalizes std CGU symbols (local in
/// the nlist, absent from the index), and an `llvm-objcopy`-rewritten member
/// can keep `N_EXT` symbols in its nlist that the index no longer carries.
/// Counting either as "provided" drops/localizes the only loadable copy and
/// the final link fails with `symbol(s) not found` for a symbol `nm` still
/// shows as `T`. Falls back to nm's extern-defined view only when the archive
/// has no index at all.
fn collect_archive_global_symbols_flat(
    llvm_nm: &Path,
    archive: &Path,
) -> std::collections::HashSet<String> {
    collect_archive_provided_symbols_by_member(llvm_nm, archive)
        .unwrap_or_default()
        .into_values()
        .flatten()
        .collect()
}

/// Run `nm --undefined-only` on an archive and parse the output into a
/// per-member map of the symbols each member *references* but does not define.
/// Same parse as [`collect_archive_symbols_by_member`]; returns `None` if nm
/// fails so callers can fall back to keeping the archive untouched.
fn collect_archive_undefined_by_member(
    llvm_nm: &Path,
    archive: &Path,
) -> Option<std::collections::HashMap<String, std::collections::HashSet<String>>> {
    let out = nm_command(llvm_nm)
        .arg("--undefined-only")
        .arg("--format=bsd")
        .arg(archive)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_nm_archive_output(&String::from_utf8_lossy(
        &out.stdout,
    )))
}

/// Locate a member after `llvm-ar x` extracted it into `extract_dir`.
///
/// COFF archives can preserve path-qualified member names (WebView2's loader
/// uses names such as `obj/.../loader_impl.obj`), but `llvm-ar x` writes those
/// members as their basename. Looking only at `extract_dir.join(member)` made
/// the extraction appear successful while silently omitting the object from
/// the rebuilt UI archive.
fn extracted_archive_member(extract_dir: &Path, member: &str) -> Option<PathBuf> {
    let exact = extract_dir.join(member);
    if exact.exists() {
        return Some(exact);
    }
    Path::new(member)
        .file_name()
        .map(|name| extract_dir.join(name))
        .filter(|path| path.exists())
}

/// Rust staticlibs can bundle Windows SDK import-library members named after
/// either a `.dll` or a `.drv` (notably the five same-named `winspool.drv`
/// members). These must come from Perry's canonical system-library link line:
/// extracting same-named import members one by one flattens/overwrites them and
/// leaves an incomplete descriptor/thunk set in the rebuilt archive.
fn is_windows_import_archive_member(member: &str) -> bool {
    Path::new(member)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("dll") || extension.eq_ignore_ascii_case("drv")
        })
}

/// Whether an rlib archive member is one of rustc's codegen units.
///
/// Rust currently names these members `<crate>.<opaque>.<cgu>.rcgu.o`; older
/// toolchains also put a literal `-cgu.` or `.cgu.` segment before the same
/// suffix. Checking for those older segments caused every UI codegen unit
/// produced by current Windows toolchains to be mistaken for an allocator
/// shim, leaving the rebuilt archive without any `perry_ui_*` exports.
fn is_rust_codegen_unit(member: &str) -> bool {
    member.ends_with(".rcgu.o")
}

/// A bundled Rust CGU (`<crate>-<disambiguator>.<crate>.<hash>-cgu.N.rcgu.o`)
/// that an evidence archive carries under its own member name, e.g. the
/// stdlib's `perry_stdlib-….perry_runtime-<same disambiguator>….rcgu.o.rcgu.o`.
/// The disambiguator pins the exact crate build, so both are one compiled crate.
fn is_same_crate_cgu_as_evidence(
    member: &str,
    evidence_members: &std::collections::HashSet<String>,
) -> bool {
    let Some((krate, rest)) = member.split_once('-') else {
        return false;
    };
    // Only the runtime: its duplicated statics (section-bounded atom and
    // layout tables, runtime state) are what makes a second copy fatal. Other
    // perry crates (perry_ffi, ...) stay: the evidence archives internalize
    // symbols of theirs that the UI crate calls.
    if krate != "perry_runtime" || !is_rust_codegen_unit(member) || !rest.contains("-cgu.") {
        return false;
    }
    evidence_members
        .iter()
        .any(|e| e.as_str() != member && e.contains(member))
}

#[cfg(test)]
mod same_crate_cgu_tests {
    use super::is_same_crate_cgu_as_evidence;

    #[test]
    fn matches_the_stdlib_copy_of_the_same_runtime_build_only() {
        let evidence: std::collections::HashSet<String> = [
            "perry_stdlib-d1281d295419b8da.perry_runtime-9d5e6f16b447e02e.perry_runtime.60af34fc42dbaba-cgu.0.rcgu.o.rcgu.o",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert!(is_same_crate_cgu_as_evidence(
            "perry_runtime-9d5e6f16b447e02e.perry_runtime.60af34fc42dbaba-cgu.0.rcgu.o",
            &evidence
        ));
        // Another build of the runtime (different disambiguator) is not the same code.
        assert!(!is_same_crate_cgu_as_evidence(
            "perry_runtime-d3df56b08535a97a.perry_runtime.e7738562c8a2e7ff-cgu.0.rcgu.o",
            &evidence
        ));
        // Other crates keep the symbol-subset rule.
        assert!(!is_same_crate_cgu_as_evidence("static_4.obj", &evidence));
        let ffi: std::collections::HashSet<String> =
            ["perry_stdlib-d1281d295419b8da.perry_ffi-0123456789abcdef.perry_ffi.1a2b3c-cgu.0.rcgu.o.rcgu.o"]
                .iter()
                .map(|s| s.to_string())
                .collect();
        assert!(!is_same_crate_cgu_as_evidence(
            "perry_ffi-0123456789abcdef.perry_ffi.1a2b3c-cgu.0.rcgu.o",
            &ffi
        ));
    }
}

/// On Windows, build a trimmed UI lib using the rlib (not staticlib).
///
/// perry-ui-windows builds as both rlib and staticlib. The staticlib bundles
/// ALL transitive deps (std, alloc, core, perry-runtime -- 314 objects).
/// perry-stdlib also bundles these. Linking both causes hundreds of duplicate
/// symbols, and /FORCE:MULTIPLE produces corrupt binaries.
///
/// The rlib contains only the UI crate's own code (one or more CGU objects).
/// We extract it and combine with UI-only deps (windows, serde, regex...) from the staticlib.
/// All shared deps come from perry-stdlib. No /FORCE:MULTIPLE needed.
///
/// **Dedup decision** (Tier 3.1, v0.5.331): when `llvm-nm` is available, drop a
/// staticlib member only if **every** defined symbol it carries is also
/// defined in (a) the rlib (when present) or (b) one of the standalone
/// `libperry_stdlib.a` / `libperry_runtime.a` archives. Members with any
/// unique symbol — typical for crate-specific generic monomorphizations
/// like `hashbrown::raw::RawTable<HashMap<i64, gtk4::Widget>>::reserve_rehash`
/// — are kept. The previous name-pattern approach (e.g. `m.contains(
/// "perry_runtime-")`) was evidence-free and over-pruned on Linux when the
/// bundling staticlib carried unique CGUs (#181 part B). Falls back to the
/// legacy name-pattern when `llvm-nm` isn't installed.
pub(super) fn strip_duplicate_objects_from_lib(lib_path: &PathBuf) -> Result<PathBuf> {
    strip_duplicate_objects_from_lib_with_evidence(lib_path, StdlibEvidence::Locate)
}

/// Where the dedup evidence for `libperry_stdlib.a` comes from — i.e. whether
/// its symbols may be counted as "provided elsewhere" when deciding to DROP a
/// staticlib member.
///
/// #8455: the evidence set must equal the set of archives actually on the
/// final link line. A pure-UI macOS program links runtime + UI lib but NOT
/// stdlib, yet the trim counted stdlib's symbols as provided and dropped the
/// UI staticlib's bundled-std members. Whenever the release-profile (thin-LTO)
/// runtime archive internalizes one of those std CGUs (e.g.
/// `<Stdout as Write>::flush`, referenced by `PerryTestExitTarget::test_exit`),
/// nothing on the line defines it and every UI doc-test fails at link.
pub(super) enum StdlibEvidence<'a> {
    /// stdlib WILL be on the final link line at exactly this path.
    Linked(&'a Path),
    /// stdlib will NOT be on the final link line — its symbols must not
    /// count as provided.
    NotLinked,
    /// The caller does not know the final link composition — locate stdlib
    /// next to the lib / via `find_stdlib_library` (legacy behavior; used by
    /// the tier-3 native-binding dedup, where stdlib is always linked).
    Locate,
}

pub(super) fn strip_duplicate_objects_from_lib_with_evidence(
    lib_path: &PathBuf,
    stdlib_evidence: StdlibEvidence<'_>,
) -> Result<PathBuf> {
    let lib_name = lib_path.file_name().and_then(|f| f.to_str()).unwrap_or("?");
    let is_win_lib = lib_name.ends_with(".lib");
    eprintln!("[strip-dedup] Processing: {}", lib_path.display());

    let llvm_ar = match find_llvm_tool_or_beside_lld("llvm-ar").or_else(|| {
        if is_win_lib {
            None
        } else {
            find_path_tool("ar")
        }
    }) {
        Some(ar) => {
            eprintln!("[strip-dedup] ar found: {}", ar.display());
            ar
        }
        None => {
            eprintln!("[strip-dedup] ar not found, skipping dedup for {lib_name}");
            return Err(anyhow::anyhow!("ar not found"));
        }
    };

    // Canonicalize the staticlib path
    let abs_staticlib = std::fs::canonicalize(lib_path)?;

    // List staticlib members
    let staticlib_out = Command::new(&llvm_ar)
        .arg("t")
        .arg(&abs_staticlib)
        .output()?;
    if !staticlib_out.status.success() {
        let stderr = String::from_utf8_lossy(&staticlib_out.stderr);
        return Err(anyhow::anyhow!(
            "failed to list members of {lib_name}: {stderr}"
        ));
    }
    let staticlib_members: Vec<String> = String::from_utf8_lossy(&staticlib_out.stdout)
        .lines()
        .map(|l| l.to_string())
        .collect();
    eprintln!(
        "[strip-dedup] {lib_name}: {} total members",
        staticlib_members.len()
    );

    // Determine library naming convention from the input lib
    let (stdlib_name, runtime_name) = if is_win_lib {
        ("perry_stdlib.lib", "perry_runtime.lib")
    } else {
        ("libperry_stdlib.a", "libperry_runtime.a")
    };
    // The instrumented variant's wrappers dedupe against its own archives.
    let (stdlib_name, runtime_name) = (
        super::optimized_libs::variant_archive_name(stdlib_name),
        super::optimized_libs::variant_archive_name(runtime_name),
    );
    let (stdlib_name, runtime_name) = (stdlib_name.as_str(), runtime_name.as_str());
    // Determine target for find_stdlib_library / find_library search
    let search_target: Option<&str> = if is_win_lib {
        Some("windows")
    } else if lib_name.contains("_ios") {
        Some("ios")
    } else if lib_name.contains("_visionos") {
        Some("visionos")
    } else if lib_name.contains("_tvos") {
        Some("tvos")
    } else if lib_name.contains("_watchos") {
        Some("watchos")
    } else {
        None
    };

    // Find perry-stdlib members so we can compute the set difference.
    // #8455: only when stdlib is actually evidence — see `StdlibEvidence`.
    let stdlib_path: Option<PathBuf> = match stdlib_evidence {
        StdlibEvidence::Linked(path) => Some(path.to_path_buf()),
        StdlibEvidence::NotLinked => {
            eprintln!(
                "[strip-dedup] {stdlib_name} excluded from evidence: not on the final link line"
            );
            None
        }
        StdlibEvidence::Locate => lib_path
            .parent()
            .map(|p| p.join(stdlib_name))
            .filter(|p| p.exists())
            .or_else(|| find_stdlib_library(search_target)),
    };

    let mut exclude_members: std::collections::HashSet<String> = std::collections::HashSet::new();

    if let Some(ref sp) = stdlib_path {
        let abs_sp = std::fs::canonicalize(sp).unwrap_or(sp.clone());
        if let Ok(out) = Command::new(&llvm_ar).arg("t").arg(&abs_sp).output() {
            let count_before = exclude_members.len();
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                exclude_members.insert(line.to_string());
            }
            eprintln!(
                "[strip-dedup] {stdlib_name} found: {} — {} members loaded",
                abs_sp.display(),
                exclude_members.len() - count_before
            );
        } else {
            eprintln!(
                "[strip-dedup] WARNING: failed to list {stdlib_name} at {}",
                abs_sp.display()
            );
        }
    } else {
        eprintln!("[strip-dedup] WARNING: {stdlib_name} not found (searched next to lib and via find_stdlib_library)");
    }

    // Also find perry_runtime members
    let runtime_path = lib_path
        .parent()
        .map(|p| p.join(runtime_name))
        .filter(|p| p.exists())
        .or_else(|| find_library(runtime_name, search_target));

    if let Some(ref rp) = runtime_path {
        let abs_rp = std::fs::canonicalize(rp).unwrap_or(rp.clone());
        if let Ok(out) = Command::new(&llvm_ar).arg("t").arg(&abs_rp).output() {
            let count_before = exclude_members.len();
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                exclude_members.insert(line.to_string());
            }
            eprintln!(
                "[strip-dedup] {runtime_name} found: {} — {} members loaded",
                abs_rp.display(),
                exclude_members.len() - count_before
            );
        } else {
            eprintln!(
                "[strip-dedup] WARNING: failed to list {runtime_name} at {}",
                abs_rp.display()
            );
        }
    } else {
        eprintln!("[strip-dedup] WARNING: {runtime_name} not found (searched next to lib and via find_library)");
    }

    eprintln!(
        "[strip-dedup] Total exclude set: {} members from stdlib+runtime .lib files",
        exclude_members.len()
    );

    // Try to find the rlib alongside the staticlib
    // .lib → lib<name>.rlib, .a (already has lib prefix) → lib<name>.rlib
    let rlib_name = lib_path
        .file_name()
        .and_then(|f| f.to_str())
        .map(|f| {
            if f.ends_with(".lib") {
                format!("lib{}", f.replace(".lib", ".rlib"))
            } else {
                // .a files: libfoo.a → libfoo.rlib
                f.replace(".a", ".rlib")
            }
        })
        .unwrap_or_default();
    let rlib_path = lib_path.with_file_name(&rlib_name);
    let has_rlib = rlib_path.exists();
    eprintln!(
        "[strip-dedup] rlib {}: {}",
        if has_rlib { "found" } else { "NOT found" },
        rlib_path.display()
    );

    let rlib_objects: Vec<String> = if has_rlib {
        let abs_rlib = std::fs::canonicalize(&rlib_path)?;
        let rlib_out = Command::new(&llvm_ar).arg("t").arg(&abs_rlib).output()?;
        let objs: Vec<String> = String::from_utf8_lossy(&rlib_out.stdout)
            .lines()
            .filter(|l| l.ends_with(".o"))
            .map(|l| l.to_string())
            .collect();
        eprintln!("[strip-dedup] rlib has {} .o members", objs.len());
        objs
    } else {
        Vec::new()
    };

    // Determine the UI crate name from the staticlib filename
    let _ui_crate_name = lib_path.file_stem().and_then(|f| f.to_str()).unwrap_or("");

    // Filter: keep only objects unique to this lib.
    //
    // **Symbol-set comparison** (Tier 3.1): when `llvm-nm` is available,
    // build the union of symbols provided by (a) the rlib (which we
    // extract anyway), (b) the standalone `libperry_stdlib.a`, and (c)
    // the standalone `libperry_runtime.a`. Drop a staticlib member only
    // if **every** symbol it defines is also in that union — meaning the
    // linker can resolve every reference to those symbols from one of
    // the other inputs. Members with even one unique symbol (typical
    // for crate-specific generic monomorphizations) are kept.
    //
    // The previous code dropped by name-pattern (`perry_runtime-` /
    // `perry_stdlib-` member name prefix), which silently stripped
    // unique CGUs and broke Linux builds (#181 part B, v0.5.320). The
    // fragile UI-crate-prefix dedup that compared the staticlib member
    // name to the first rlib object's name prefix is also gone — the
    // rlib's symbols are now part of the provided set, so any member
    // whose contents are fully duplicated by the rlib gets dropped on
    // evidence rather than naming convention.
    //
    // Falls back to the legacy `.dll` / `compiler_builtins` short-circuits
    // plus the rlib name-prefix check when llvm-nm isn't available.
    let llvm_nm = find_nightly_llvm_tool("llvm-nm")
        .or_else(|| find_llvm_tool_or_beside_lld("llvm-nm"))
        .or_else(|| (!is_win_lib).then(|| find_path_tool("nm")).flatten());
    let nm_works = llvm_nm.as_ref().is_some_and(|nm| {
        // Probe with a trivial call; if it can't even run, skip the
        // symbol-set path entirely.
        Command::new(nm)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if is_win_lib && !nm_works {
        return Err(anyhow::anyhow!(
            "llvm-nm is required for evidence-based COFF archive dedup"
        ));
    }

    // Build provided-symbols union when nm is available.
    let provided_symbols: std::collections::HashSet<String> = if nm_works {
        let nm = llvm_nm.as_ref().expect("nm_works ⇒ Some");
        let mut syms: std::collections::HashSet<String> = std::collections::HashSet::new();
        if has_rlib {
            let abs_rlib = std::fs::canonicalize(&rlib_path).unwrap_or_else(|_| rlib_path.clone());
            let n = syms.len();
            syms.extend(collect_archive_global_symbols_flat(nm, &abs_rlib));
            eprintln!("[strip-dedup] rlib symbols loaded: {}", syms.len() - n);
        }
        if let Some(ref sp) = stdlib_path {
            let abs = std::fs::canonicalize(sp).unwrap_or_else(|_| sp.clone());
            let n = syms.len();
            syms.extend(collect_archive_global_symbols_flat(nm, &abs));
            eprintln!(
                "[strip-dedup] {stdlib_name} symbols loaded: {}",
                syms.len() - n
            );
        }
        if let Some(ref rp) = runtime_path {
            let abs = std::fs::canonicalize(rp).unwrap_or_else(|_| rp.clone());
            let n = syms.len();
            syms.extend(collect_archive_global_symbols_flat(nm, &abs));
            eprintln!(
                "[strip-dedup] {runtime_name} symbols loaded: {}",
                syms.len() - n
            );
        }
        syms
    } else {
        eprintln!("[strip-dedup] llvm-nm unavailable — falling back to name-pattern dedup");
        std::collections::HashSet::new()
    };

    // Per-member symbols of the bundling staticlib (lazy-init to skip the
    // whole nm parse if nm isn't usable). Extern-only on both sides of the
    // subset test (#8455): a member's LOCAL definitions can never be
    // referenced from another object, so they are irrelevant to "can every
    // reference to this member resolve elsewhere?" — and evidence-side
    // locals (e.g. thin-LTO-internalized std CGUs in the runtime archive)
    // cannot satisfy an external reference at all.
    let staticlib_member_symbols = if nm_works {
        let nm = llvm_nm.as_ref().expect("nm_works ⇒ Some");
        collect_archive_global_symbols_by_member(nm, &abs_staticlib).unwrap_or_default()
    } else {
        std::collections::HashMap::new()
    };
    if is_win_lib && staticlib_member_symbols.is_empty() {
        return Err(anyhow::anyhow!(
            "llvm-nm could not read the COFF archive symbol tables of {lib_name}"
        ));
    }
    if is_win_lib && provided_symbols.is_empty() {
        return Err(anyhow::anyhow!(
            "no evidence sources found for {lib_name}: {stdlib_name}/{runtime_name} (and no rlib) \
             were not located, so COFF archive dedup has nothing to compare against"
        ));
    }

    let mut excluded_by_subset = 0usize;
    let mut excluded_by_pattern = 0usize;
    let ui_only_deps: Vec<&String> = staticlib_members
        .iter()
        .filter(|m| {
            if is_windows_import_archive_member(m) {
                return false;
            }
            if m.contains("compiler_builtins") {
                excluded_by_pattern += 1;
                return false;
            }

            // Symbol-set path: drop only if every defined symbol is also
            // provided elsewhere. Members with no defined symbols (e.g.
            // marker TUs, inline-only headers) are kept defensively.
            if nm_works {
                if let Some(member_syms) = staticlib_member_symbols.get(m.as_str()) {
                    if !member_syms.is_empty()
                        && member_syms.iter().all(|s| provided_symbols.contains(s))
                    {
                        excluded_by_subset += 1;
                        return false;
                    }
                }
                // COFF: the UI staticlib's bundled perry-runtime CGU is never a
                // symbol subset of the stdlib/runtime archives (their thin-LTO
                // build internalizes the runtime's own generic instances), so
                // it survives the test above. /WHOLEARCHIVE then links a second
                // copy of the runtime, and its `.perryatm$a` / `.perrylay$a`
                // bound markers land next to the first copy's: the atom and
                // layout tables start 8 bytes early and every perry/ui program
                // crashes in `js_shape_run_static_seed`. A member whose exact
                // CGU name (crate name + disambiguator hash + CGU) is part of an
                // evidence member's name is the same compiled crate, so the
                // evidence copy is authoritative.
                if is_win_lib && is_same_crate_cgu_as_evidence(m, &exclude_members) {
                    excluded_by_pattern += 1;
                    return false;
                }
                if is_win_lib && m.starts_with("perry_runtime-") && is_rust_codegen_unit(m) {
                    eprintln!(
                        "[strip-dedup] warning: {lib_name} bundles a perry-runtime build ({m}) that \
                         {stdlib_name} does not contain; the program links two runtimes and will \
                         likely crash at startup. Build them in one cargo invocation: \
                         cargo build --release -p perry-runtime-static -p perry-stdlib-static -p perry-ui-windows"
                    );
                }
                // Member not found in nm output → keep (defensive — could be
                // a Mach-O archive nm version skew).
                return true;
            }

            // Fallback: legacy name-pattern when nm is unavailable. The
            // `exclude_members` set is from `ar t` member names (recorded
            // for diagnostics). We don't actually drop on this in the new
            // logic because name collisions between archives don't imply
            // symbol overlap (#181 Arch Linux), but on the no-nm fallback
            // we restore the rlib-prefix shortcut so the UI crate's own
            // CGUs aren't double-included.
            if exclude_members.contains(m.as_str()) {
                // Counted only — not excluded. Same reasoning as #181.
            }
            if has_rlib {
                if let Some(prefix) = rlib_objects
                    .first()
                    .and_then(|o| o.split('.').next())
                    .and_then(|s| s.split('-').next())
                {
                    if m.starts_with(&format!("{}-", prefix)) {
                        excluded_by_pattern += 1;
                        return false;
                    }
                }
            }
            true
        })
        .collect();

    eprintln!("[strip-dedup] {lib_name}: keeping {} of {} members (excluded: {} by symbol-subset, {} by name pattern)",
        ui_only_deps.len(), staticlib_members.len(), excluded_by_subset, excluded_by_pattern);

    // Write trimmed lib to a temp directory — the source lib may be on a read-only mount (e.g. Docker)
    let tmp_base = strip_tmp_base();
    let trimmed_lib = tmp_base.join(format!("_{lib_name}_trimmed.lib"));
    let extract_dir = tmp_base.join(format!("_{lib_name}_extract"));
    let _ = std::fs::remove_dir_all(&extract_dir);
    std::fs::create_dir_all(&extract_dir)?;

    let mut all_objects: Vec<std::path::PathBuf> = Vec::new();

    // If we have an rlib, extract UI crate objects from it (skipping alloc shims).
    if has_rlib {
        let abs_rlib = std::fs::canonicalize(&rlib_path)?;
        let mut rlib_extracted = 0usize;
        let mut rlib_skipped = 0usize;
        for (member_index, member) in rlib_objects.iter().enumerate() {
            if !is_rust_codegen_unit(member) {
                rlib_skipped += 1;
                continue;
            }
            let out = Command::new(&llvm_ar)
                .arg("x")
                .arg(&abs_rlib)
                .arg(member)
                .current_dir(&extract_dir)
                .output()?;
            if out.status.success() {
                if let Some(extracted) = extracted_archive_member(&extract_dir, member) {
                    // Move every extracted object to a unique flat name before
                    // extracting the next member. Two path-qualified members
                    // may share a basename, and llvm-ar would otherwise
                    // overwrite the earlier one.
                    let normalized = extract_dir.join(format!("rlib_{member_index}.obj"));
                    std::fs::rename(extracted, &normalized)?;
                    all_objects.push(normalized);
                    rlib_extracted += 1;
                }
            }
        }
        eprintln!(
            "[strip-dedup] rlib: extracted {rlib_extracted}, skipped {rlib_skipped} alloc shims"
        );
    }

    // Extract UI-only deps from staticlib. #854: only `extract_fail`
    // is read (the warning below); the parallel `extract_ok` counter
    // was incremented but never reported. Dropped.
    let mut extract_fail = 0usize;
    for (member_index, member) in ui_only_deps.iter().enumerate() {
        let out = Command::new(&llvm_ar)
            .arg("x")
            .arg(&abs_staticlib)
            .arg(member.as_str())
            .current_dir(&extract_dir)
            .output()?;
        if out.status.success() {
            if let Some(extracted) = extracted_archive_member(&extract_dir, member) {
                let normalized = extract_dir.join(format!("static_{member_index}.obj"));
                std::fs::rename(extracted, &normalized)?;
                all_objects.push(normalized);
            } else {
                extract_fail += 1;
            }
        } else {
            extract_fail += 1;
        }
    }
    if extract_fail > 0 {
        eprintln!("[strip-dedup] WARNING: {extract_fail} members failed to extract from staticlib");
    }

    eprintln!(
        "[strip-dedup] Building trimmed {lib_name}: {} objects total",
        all_objects.len()
    );

    rebuild_archive(&llvm_ar, &trimmed_lib, &all_objects, is_win_lib)?;

    eprintln!(
        "[strip-dedup] OK: {} -> {}",
        lib_path.display(),
        trimmed_lib.display()
    );
    let _ = std::fs::remove_dir_all(&extract_dir);
    let _ = std::fs::remove_dir_all("_perry_ui_objects");
    Ok(trimmed_lib)
}

/// Rebuild an archive without exceeding Windows' process command-line limit.
///
/// A Windows UI staticlib contains hundreds of members; passing every
/// extracted path to one `llvm-ar` invocation can exceed CreateProcess's
/// 32-KiB limit. Create the archive in bounded batches, then regenerate its
/// symbol index once at the end. COFF output is selected explicitly for
/// `.lib` archives so both link.exe and lld-link can consume the result.
fn rebuild_archive(
    llvm_ar: &Path,
    output: &Path,
    objects: &[PathBuf],
    is_coff: bool,
) -> Result<()> {
    if objects.is_empty() {
        return Err(anyhow::anyhow!("cannot create an empty trimmed archive"));
    }
    let _ = std::fs::remove_file(output);

    const MAX_BATCH_ARGUMENT_BYTES: usize = 24 * 1024;
    let mut start = 0usize;
    while start < objects.len() {
        let mut end = start;
        let mut argument_bytes = output.as_os_str().len();
        while end < objects.len() {
            let next = objects[end].as_os_str().len() + 3;
            if end > start && argument_bytes + next > MAX_BATCH_ARGUMENT_BYTES {
                break;
            }
            argument_bytes += next;
            end += 1;
        }

        let mut command = Command::new(llvm_ar);
        if start == 0 {
            if is_coff {
                command.arg("--format=coff");
            }
            command.arg("crs");
        } else {
            command.arg("r");
        }
        let result = command.arg(output).args(&objects[start..end]).output()?;
        if !result.status.success() {
            let stderr = String::from_utf8_lossy(&result.stderr);
            return Err(anyhow::anyhow!(
                "failed to create trimmed archive {}: {stderr}",
                output.display()
            ));
        }
        start = end;
    }

    let index = Command::new(llvm_ar).arg("s").arg(output).output()?;
    if !index.status.success() {
        let stderr = String::from_utf8_lossy(&index.stderr);
        return Err(anyhow::anyhow!(
            "failed to index trimmed archive {}: {stderr}",
            output.display()
        ));
    }
    Ok(())
}

pub(super) fn strip_duplicate_objects_from_well_known_lib(lib_path: &PathBuf) -> Result<PathBuf> {
    let lib_name = lib_path.file_name().and_then(|f| f.to_str()).unwrap_or("?");
    eprintln!(
        "[strip-dedup] Processing well-known wrapper: {}",
        lib_path.display()
    );

    let llvm_ar = find_llvm_tool("llvm-ar")
        .or_else(|| find_path_tool("ar"))
        .ok_or_else(|| anyhow::anyhow!("ar not found"))?;
    let objcopy = find_nightly_llvm_tool("llvm-objcopy")
        .or_else(|| find_llvm_tool("llvm-objcopy"))
        .or_else(|| find_path_tool("objcopy"))
        .ok_or_else(|| anyhow::anyhow!("objcopy not found"))?;
    let nm = find_nightly_llvm_tool("llvm-nm")
        .or_else(|| find_llvm_tool("llvm-nm"))
        .or_else(|| find_path_tool("nm"))
        .ok_or_else(|| anyhow::anyhow!("nm not found"))?;

    let abs_staticlib = std::fs::canonicalize(lib_path)?;
    let symbols_by_member = collect_archive_symbols_by_member(&nm, &abs_staticlib)
        .ok_or_else(|| anyhow::anyhow!("failed to inspect archive symbols"))?;
    // Undefined (U) symbols per member. Localizing a PANIC-runtime definition
    // that a SIBLING member of the same archive still references severs an
    // intra-archive edge: the wrapper's kept `std` cgu defines
    // `__rust_drop_panic`, its kept `panic_unwind` cgu references it, and a
    // panic=abort stdlib provides no replacement — the final link dies on
    // exactly that symbol. Skip localizing those. ALLOCATOR shims are
    // deliberately NOT guarded this way: every member references
    // `__rust_alloc`, so the guard would always skip them — and leaving the
    // wrapper's system-malloc shim global lets it beat the runtime's mimalloc
    // shim at link, which breaks the runtime's pointer classification
    // (console output silently vanishes). Allocator references always have
    // the runtime's global copy to bind to; unwind-flavor panic internals may
    // not.
    let undefined_by_member = collect_archive_undefined_by_member(&nm, &abs_staticlib)
        .ok_or_else(|| anyhow::anyhow!("failed to inspect archive undefined symbols"))?;
    let forced_symbols_by_member: std::collections::BTreeMap<String, Vec<String>> =
        symbols_by_member
            .iter()
            .filter_map(|(member, symbols)| {
                let mut forced_symbols: Vec<String> = symbols
                    .iter()
                    .filter(|symbol| {
                        force_localize_symbol(symbol)
                            && !(is_panic_unwind_symbol(symbol)
                                && undefined_by_member
                                    .iter()
                                    .any(|(m, undef)| m != member && undef.contains(*symbol)))
                    })
                    .cloned()
                    .collect();
                if forced_symbols.is_empty() {
                    None
                } else {
                    forced_symbols.sort();
                    Some((member.clone(), forced_symbols))
                }
            })
            .collect();
    if forced_symbols_by_member.is_empty() {
        return Ok(lib_path.clone());
    }

    let members_out = Command::new(&llvm_ar)
        .arg("t")
        .arg(&abs_staticlib)
        .output()?;
    if !members_out.status.success() {
        return Err(anyhow::anyhow!("failed to list archive members"));
    }
    let members: Vec<String> = String::from_utf8_lossy(&members_out.stdout)
        .lines()
        .map(|line| line.to_string())
        .collect();

    let tmp_base = strip_tmp_base();
    let extract_dir = tmp_base.join(format!("_{lib_name}_well_known_extract"));
    let _ = std::fs::remove_dir_all(&extract_dir);
    std::fs::create_dir_all(&extract_dir)?;
    let trimmed_lib = tmp_base.join(format!("_{lib_name}_trimmed.lib"));

    let extract_out = Command::new(&llvm_ar)
        .arg("x")
        .arg(&abs_staticlib)
        .current_dir(&extract_dir)
        .output()?;
    if !extract_out.status.success() {
        let stderr = String::from_utf8_lossy(&extract_out.stderr);
        return Err(anyhow::anyhow!("failed to extract {lib_name}: {stderr}"));
    }

    // Decide the container format from the extracted members, never from the
    // archive's file name. This function is handed the intermediate wrapper
    // produced by `strip_duplicate_objects_from_no_shared_deps`, which is named
    // `_<lib>_nosharedeps.lib` on EVERY platform — so an extension check claims
    // COFF on macOS and Linux as well. `llvm-ar --format=coff` then writes a
    // GNU-style symbol table whose `/` member is not a Mach-O file, and Apple's
    // linker rejects the whole archive ("archive member '/' not a mach-o file").
    let is_coff = members
        .iter()
        .filter_map(|member| extracted_archive_member(&extract_dir, member))
        .any(|member_path| object_is_coff(&member_path));

    let archive_tag: String = lib_name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                '_'
            }
        })
        .collect();
    for (member_index, (member, symbols)) in forced_symbols_by_member.iter().enumerate() {
        let member_path = extracted_archive_member(&extract_dir, member)
            .ok_or_else(|| anyhow::anyhow!("failed to locate extracted archive member {member}"))?;
        rewrite_member_symbols(
            &objcopy,
            &member_path,
            member,
            symbols,
            is_coff,
            &archive_tag,
            member_index,
        )?;
    }

    let member_paths: Vec<PathBuf> = members
        .iter()
        .map(|member| {
            extracted_archive_member(&extract_dir, member).ok_or_else(|| {
                anyhow::anyhow!("failed to locate extracted archive member {member}")
            })
        })
        .collect::<Result<_>>()?;
    rebuild_archive(&llvm_ar, &trimmed_lib, &member_paths, is_coff)?;

    eprintln!(
        "[strip-dedup] {lib_name}: localized wrapper-only globals in {} member(s)",
        forced_symbols_by_member.len()
    );
    let _ = std::fs::remove_dir_all(&extract_dir);
    Ok(trimmed_lib)
}

/// Drop a well-known wrapper's bundled `perry_runtime-*` codegen unit(s) when
/// the perry-stdlib archive that follows on the link line bundles the same
/// unit.
///
/// Wrapper staticlibs (perry-ext-http, …) bundle their whole Rust dep graph,
/// including a full copy of perry-runtime. In the wrappers-BEFORE-stdlib link
/// shapes (`prefer_well_known_before_stdlib`: out-of-tree prebuilt stdlib and
/// the auto-optimize archives-fresh fast path), that bundled copy becomes the
/// first-definition winner for every extern runtime symbol the user object
/// references (`js_wait_for_event`, `js_promise_run_microtasks`, …). Meanwhile
/// perry-stdlib's own code keeps using ITS bundled runtime copy through
/// LTO-promoted internal references (`.llvm.`-suffixed names resolve only
/// intra-archive). The process then runs TWO disjoint copies of the runtime's
/// mutable globals — two event-pump wait-driver slots, two microtask queues,
/// two exception states. Concretely: an async task spawned by stdlib code
/// (fetch) registers its wait-driver in stdlib's copy, the main loop's
/// `js_wait_for_event` — resolved from the wrapper's copy — reads a
/// never-written slot, falls back to the condvar park, and every spawned task
/// starves forever.
///
/// Decision rule (evidence-based, per the v0.5.331 dedup standard — see
/// [`strip_duplicate_objects_from_lib`]): a `perry_runtime-*` member is
/// dropped only when BOTH hold:
///  1. the stdlib archive bundles the same codegen unit — matched by member
///     name containment, since stdlib's packaging renames members to
///     `perry_stdlib-<hash>.<original-member-name>.rcgu.o` (same crate + cgu
///     hash ⇒ same rlib input, identical extern surface);
///  2. every symbol it defines that a *sibling* member references is also
///     defined by the stdlib archive (a sibling referencing one of the copy's
///     LTO-promoted `.llvm.` internals would go undefined — keep the member).
/// Anything the user object needs beyond stdlib's copy is provided by the
/// standalone `libperry_runtime.a` gap-filler linked after stdlib (the
/// long-standing DCE-fallback contract in `build_and_run_link`).
///
/// Non-fatal by construction: any nm/ar failure or rule miss returns the
/// original archive unchanged.
pub(super) fn strip_bundled_runtime_from_well_known_lib(
    lib_path: &PathBuf,
    stdlib_lib: &Path,
) -> Result<PathBuf> {
    let lib_name = lib_path.file_name().and_then(|f| f.to_str()).unwrap_or("?");

    let llvm_ar = find_llvm_tool("llvm-ar")
        .or_else(|| find_path_tool("ar"))
        .ok_or_else(|| anyhow::anyhow!("ar not found"))?;
    let nm = find_nightly_llvm_tool("llvm-nm")
        .or_else(|| find_llvm_tool("llvm-nm"))
        .or_else(|| find_path_tool("nm"))
        .ok_or_else(|| anyhow::anyhow!("nm not found"))?;

    let abs_lib = std::fs::canonicalize(lib_path)?;
    let abs_stdlib = std::fs::canonicalize(stdlib_lib)?;

    let list_members = |archive: &Path| -> Result<Vec<String>> {
        let out = Command::new(&llvm_ar).arg("t").arg(archive).output()?;
        if !out.status.success() {
            return Err(anyhow::anyhow!(
                "failed to list members of {}",
                archive.display()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| l.to_string())
            .collect())
    };

    let members = list_members(&abs_lib)?;
    let candidates: Vec<String> = members
        .iter()
        .filter(|m| m.starts_with("perry_runtime-"))
        .cloned()
        .collect();
    if candidates.is_empty() {
        return Ok(lib_path.clone());
    }

    // Rule 1: stdlib must bundle the same codegen unit (renamed member
    // contains the original member name verbatim).
    let stdlib_members = list_members(&abs_stdlib)?;
    let candidates: Vec<String> = candidates
        .into_iter()
        .filter(|c| stdlib_members.iter().any(|s| s.contains(c.as_str())))
        .collect();
    if candidates.is_empty() {
        return Ok(lib_path.clone());
    }

    // Rule 2: no sibling member may depend on a symbol only this copy defines.
    let defined_by_member = collect_archive_symbols_by_member(&nm, &abs_lib)
        .ok_or_else(|| anyhow::anyhow!("failed to inspect defined symbols of {lib_name}"))?;
    let undefined_by_member = collect_archive_undefined_by_member(&nm, &abs_lib)
        .ok_or_else(|| anyhow::anyhow!("failed to inspect undefined symbols of {lib_name}"))?;
    let stdlib_defined = collect_archive_global_symbols_flat(&nm, &abs_stdlib);
    if stdlib_defined.is_empty() {
        return Err(anyhow::anyhow!(
            "failed to inspect stdlib symbols (empty set)"
        ));
    }
    let candidate_set: std::collections::BTreeSet<&String> = candidates.iter().collect();
    let sibling_undefined: std::collections::HashSet<&String> = undefined_by_member
        .iter()
        .filter(|(m, _)| !candidate_set.contains(m))
        .flat_map(|(_, syms)| syms.iter())
        .collect();
    let empty = std::collections::HashSet::new();
    let removable: Vec<&String> = candidates
        .iter()
        .filter(|c| {
            let defined = defined_by_member.get(*c).unwrap_or(&empty);
            let unsatisfied: Vec<&&String> = sibling_undefined
                .iter()
                .filter(|s| defined.contains(**s) && !stdlib_defined.contains(**s))
                .collect();
            if !unsatisfied.is_empty() {
                eprintln!(
                    "[strip-dedup] {lib_name}: keeping bundled {c} — {} sibling-referenced \
                     symbol(s) not provided by stdlib (e.g. {})",
                    unsatisfied.len(),
                    unsatisfied[0]
                );
            }
            unsatisfied.is_empty()
        })
        .collect();
    if removable.is_empty() {
        return Ok(lib_path.clone());
    }

    let tmp_base = strip_tmp_base();
    let extract_dir = tmp_base.join(format!("_{lib_name}_noruntime_extract"));
    let _ = std::fs::remove_dir_all(&extract_dir);
    std::fs::create_dir_all(&extract_dir)?;
    let trimmed_lib = tmp_base.join(format!("_{lib_name}_noruntime.lib"));
    let _ = std::fs::remove_file(&trimmed_lib);

    let extract_out = Command::new(&llvm_ar)
        .arg("x")
        .arg(&abs_lib)
        .current_dir(&extract_dir)
        .output()?;
    if !extract_out.status.success() {
        let stderr = String::from_utf8_lossy(&extract_out.stderr);
        return Err(anyhow::anyhow!("failed to extract {lib_name}: {stderr}"));
    }

    let remove_set: std::collections::BTreeSet<&String> = removable.iter().copied().collect();
    let mut ar_cmd = Command::new(&llvm_ar);
    ar_cmd.arg("crs").arg(&trimmed_lib);
    for member in &members {
        if remove_set.contains(member) {
            continue;
        }
        ar_cmd.arg(extract_dir.join(member));
    }
    let ar_out = ar_cmd.output()?;
    if !ar_out.status.success() {
        let stderr = String::from_utf8_lossy(&ar_out.stderr);
        return Err(anyhow::anyhow!(
            "failed to create runtime-stripped archive for {lib_name}: {stderr}"
        ));
    }

    eprintln!(
        "[strip-dedup] {lib_name}: dropped {} bundled perry-runtime member(s) \
         (stdlib provides the single runtime copy)",
        remove_set.len()
    );
    let _ = std::fs::remove_dir_all(&extract_dir);
    Ok(trimmed_lib)
}

/// Mach-O companion to the well-known dropper for the prebuilt UI staticlib.
/// The UI lib ships from the release bundle, so every dependency copy it
/// bundles — perry-runtime, std, itoa, data-encoding, … — comes from a
/// foreign crate graph: member names can never match the (auto-optimized,
/// locally rebuilt) stdlib's bundled copies, Rule 1 of
/// [`strip_bundled_runtime_from_well_known_lib`] can't fire, and on Mach-O —
/// where ld64.lld has no `--allow-multiple-definition` — both copies load and
/// the link dies with duplicate `_js_*` / std / itoa externs.
///
/// The bundled members cannot simply be dropped: sibling UI members reach
/// shared-generic monomorphizations instantiated inside them
/// (`RawVec::grow_one`, `hashbrown::…::reserve_rehash`) whose symbol hashes
/// embed the foreign crate fingerprint — no locally rebuilt archive can ever
/// provide those. Instead, LOCALIZE every global a member defines that the
/// actually-linked stdlib/runtime archives also export: sibling references
/// rebind to the single linked copy (one set of runtime/std mutable state —
/// the #5920 invariant), each member keeps exporting only its unique
/// generics, and whatever becomes unreferenced dead-strips
/// (SUBSECTIONS_VIA_SYMBOLS). No global remains defined on both sides, so
/// the duplicate-symbol errors are structurally gone.
///
/// Non-fatal by construction: any nm/ar/objcopy failure returns the original
/// archive unchanged at the callsite.
pub(super) fn dedup_ui_lib_against_linked_libs(
    lib_path: &PathBuf,
    reference_libs: &[&Path],
) -> Result<PathBuf> {
    let lib_name = lib_path.file_name().and_then(|f| f.to_str()).unwrap_or("?");

    let llvm_ar = find_llvm_tool("llvm-ar")
        .or_else(|| find_path_tool("ar"))
        .ok_or_else(|| anyhow::anyhow!("ar not found"))?;
    let objcopy = find_nightly_llvm_tool("llvm-objcopy")
        .or_else(|| find_llvm_tool("llvm-objcopy"))
        .or_else(|| find_path_tool("objcopy"))
        .ok_or_else(|| anyhow::anyhow!("objcopy not found"))?;
    let nm = find_nightly_llvm_tool("llvm-nm")
        .or_else(|| find_llvm_tool("llvm-nm"))
        .or_else(|| find_path_tool("nm"))
        .ok_or_else(|| anyhow::anyhow!("nm not found"))?;

    let abs_lib = std::fs::canonicalize(lib_path)?;

    let out = Command::new(&llvm_ar).arg("t").arg(&abs_lib).output()?;
    if !out.status.success() {
        return Err(anyhow::anyhow!("failed to list members of {lib_name}"));
    }
    let members: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.to_string())
        .collect();

    // Union of the external symbols provided by the archives actually on the
    // link line (auto-optimized or prebuilt stdlib + the standalone runtime
    // gap-filler). Extern-only: a local definition over there cannot satisfy
    // a reference rebound away from the bundled copy.
    let mut linked_globals: std::collections::HashSet<String> = std::collections::HashSet::new();
    for reference in reference_libs {
        let abs_ref = std::fs::canonicalize(reference)?;
        linked_globals.extend(collect_archive_global_symbols_flat(&nm, &abs_ref));
    }
    if linked_globals.is_empty() {
        return Err(anyhow::anyhow!(
            "failed to inspect linked stdlib/runtime symbols (empty set)"
        ));
    }

    let defined_by_member = collect_archive_global_symbols_by_member(&nm, &abs_lib)
        .ok_or_else(|| anyhow::anyhow!("failed to inspect defined symbols of {lib_name}"))?;

    // Per member: the externally-defined symbols that must SURVIVE as globals
    // (not provided by any linked archive). Everything else gets localized —
    // expressed as a `--keep-global-symbols` keep-list rather than a
    // `--localize-symbols` drop-list, because llvm-objcopy's localize path
    // leaves LC_DYSYMTAB inconsistent on Mach-O (nextdefsym=0 while N_EXT
    // symbols remain in the nlist). llvm-ar's archive index builder and ld64
    // both trust LC_DYSYMTAB, so a partially-localized member's surviving
    // exports vanished from the archive index and the final link failed with
    // "symbol(s) not found" for symbols nm could still see as `T` (#8455 —
    // every macOS UI doc-test). `--keep-global-symbols` rewrites the symbol
    // table consistently.
    let mut to_keep_by_member: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    let mut total_localized = 0usize;
    for member in &members {
        let Some(defined) = defined_by_member.get(member) else {
            continue;
        };
        let duplicated = defined
            .iter()
            .filter(|s| linked_globals.contains(*s))
            .count();
        if duplicated == 0 {
            continue;
        }
        let mut keep: Vec<String> = defined
            .iter()
            .filter(|s| !linked_globals.contains(*s))
            .cloned()
            .collect();
        keep.sort();
        total_localized += duplicated;
        to_keep_by_member.insert(member.clone(), keep);
    }
    if to_keep_by_member.is_empty() {
        return Ok(lib_path.clone());
    }
    eprintln!(
        "[strip-dedup] {lib_name}: localizing {total_localized} bundled global(s) across \
         {} member(s) already provided by the linked stdlib/runtime",
        to_keep_by_member.len()
    );

    let tmp_base = strip_tmp_base();
    let extract_dir = tmp_base.join(format!("_{lib_name}_uiruntime_extract"));
    let _ = std::fs::remove_dir_all(&extract_dir);
    std::fs::create_dir_all(&extract_dir)?;
    let trimmed_lib = tmp_base.join(format!("_{lib_name}_uiruntime.lib"));
    let _ = std::fs::remove_file(&trimmed_lib);

    let extract_out = Command::new(&llvm_ar)
        .arg("x")
        .arg(&abs_lib)
        .current_dir(&extract_dir)
        .output()?;
    if !extract_out.status.success() {
        let stderr = String::from_utf8_lossy(&extract_out.stderr);
        return Err(anyhow::anyhow!("failed to extract {lib_name}: {stderr}"));
    }

    for (member, keep_globals) in &to_keep_by_member {
        let member_path = extract_dir.join(member);
        let list_path = extract_dir.join(format!("{member}.keep-globals-list"));
        std::fs::write(&list_path, keep_globals.join("\n"))?;
        let out = Command::new(&objcopy)
            .arg(format!("--keep-global-symbols={}", list_path.display()))
            .arg(&member_path)
            .output()?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(anyhow::anyhow!(
                "failed to localize bundled runtime globals in {member}: {stderr}"
            ));
        }
        let _ = std::fs::remove_file(&list_path);
    }

    let mut ar_cmd = Command::new(&llvm_ar);
    ar_cmd.arg("crs").arg(&trimmed_lib);
    for member in &members {
        ar_cmd.arg(extract_dir.join(member));
    }
    let ar_out = ar_cmd.output()?;
    if !ar_out.status.success() {
        let stderr = String::from_utf8_lossy(&ar_out.stderr);
        return Err(anyhow::anyhow!(
            "failed to create runtime-localized archive for {lib_name}: {stderr}"
        ));
    }

    let _ = std::fs::remove_dir_all(&extract_dir);
    Ok(trimmed_lib)
}

/// Issue #5928 (companion to #5920/#5921): `strip_bundled_runtime_from_well_known_lib`
/// only targets `perry_runtime-*` codegen-unit members. When a program links
/// MULTIPLE well-known libraries that each independently bundle a full
/// "shared tokio" HTTP-client stack (e.g. both `http` and `fastify` need
/// tokio/hyper_util/h2/rustls/reqwest/ring), the SAME duplication shape
/// recurs for every shared transitive dependency those libraries have in
/// common with `libperry_stdlib.a` (which also bundles its own copies for
/// fetch/https/websocket support) — `std`/`core`/`alloc` themselves included.
/// macOS's current linker has no `-multiply_defined suppress` / `-ld_classic`
/// escape hatch anymore (verified obsolete on current toolchains), so these
/// surface as hard `ld: duplicate symbol` link failures rather than
/// first-definition-wins warnings.
///
/// This applies the SAME two safety rules as
/// `strip_bundled_runtime_from_well_known_lib` (stdlib bundles a name-matched
/// codegen unit whose archive-index exports cover the replacement; no OTHER
/// kept member depends on a symbol only the duplicate-candidate provides) to
/// EVERY member, not just `perry_runtime-`
/// ones — a naive one-shot widening is NOT safe (candidates can depend on
/// EACH OTHER, e.g. `hyper_util`'s object referencing a symbol only
/// `tokio`'s object defines, both bundled in the same well-known lib and
/// both initially flagged as removable — removing both in one pass without
/// checking inter-candidate edges can silently drop something still
/// needed), so this is a FIXED-POINT iteration: each round recomputes
/// "undefined symbol references from every member NOT currently marked for
/// removal" against the SHRINKING kept-set, and protects (un-marks) any
/// still-marked candidate whose defined symbols are needed by that kept-set
/// and aren't covered by its matched stdlib member. Repeats until no candidate
/// is newly protected in a round. Verified safe against the `issue_5920_wrapper_
/// bundled_runtime_async_starvation` regression test (that test requires
/// `PERRY_LLVM_OBJCOPY`/`PERRY_LLVM_NM`/`PERRY_LLVM_AR` — or `llvm-objcopy`/
/// `llvm-nm`/`llvm-ar` on `PATH` — to actually exercise the strip-dedup
/// path at all; without them it silently no-ops and produces a much later,
/// confusing "N duplicate symbols" `ld` failure with no indication dedup
/// was skipped).
///
/// Reduces, but does not always fully eliminate, duplicate symbols for
/// programs needing several LARGE, deeply-interconnected well-known
/// libraries simultaneously (e.g. both `http` and `fastify`, each pulling
/// in the full reqwest/hyper_util/h2/rustls stack) — Rule 2 conservatively
/// protects more members as the dependency graph within a single archive
/// grows, since more of them turn out to be referenced by a sibling that
/// itself can't be removed. Fully eliminates duplicates for simpler
/// well-known libraries (e.g. `net`, `ws`) whose bundled
/// dependency graphs are smaller.
///
/// `replacement_is_link_reachable` records a final-link property, not an
/// archive property (#9276). When false, a matching stdlib armap entry cannot
/// satisfy references opened by retained wrapper members, so their local
/// provider must survive regardless of the indexed replacement surface.
pub(super) fn strip_bundled_shared_deps_from_well_known_lib(
    lib_path: &PathBuf,
    stdlib_lib: &Path,
    replacement_is_link_reachable: bool,
) -> Result<PathBuf> {
    let lib_name = lib_path.file_name().and_then(|f| f.to_str()).unwrap_or("?");

    let llvm_ar = find_llvm_tool("llvm-ar")
        .or_else(|| find_path_tool("ar"))
        .ok_or_else(|| anyhow::anyhow!("ar not found"))?;
    let nm = find_nightly_llvm_tool("llvm-nm")
        .or_else(|| find_llvm_tool("llvm-nm"))
        .or_else(|| find_path_tool("nm"))
        .ok_or_else(|| anyhow::anyhow!("nm not found"))?;

    let abs_lib = std::fs::canonicalize(lib_path)?;
    let abs_stdlib = std::fs::canonicalize(stdlib_lib)?;

    let list_members = |archive: &Path| -> Result<Vec<String>> {
        let out = Command::new(&llvm_ar).arg("t").arg(archive).output()?;
        if !out.status.success() {
            return Err(anyhow::anyhow!(
                "failed to list members of {}",
                archive.display()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| l.to_string())
            .collect())
    };

    let members = list_members(&abs_lib)?;

    // Rule 1: stdlib must bundle the identical codegen unit (its renamed
    // member contains this well-known lib's member name verbatim). No
    // crate-name restriction — the fixed-point loop below is what makes
    // considering every member safe.
    let stdlib_members = list_members(&abs_stdlib)?;
    let candidates: std::collections::BTreeSet<String> = members
        .iter()
        .filter(|m| {
            stdlib_members.iter().any(|s| s.contains(m.as_str()))
                // std's bundled panic runtime. The wrapper (built
                // panic=unwind) bundles `panic_unwind-*`; a panic=abort
                // stdlib bundles `panic_abort-*` under a DIFFERENT member
                // name, so the name-containment rule above never nominates
                // it — the stale unwind copy survives, and its reference to
                // std's `__rustc` shim (`__rust_drop_panic`), whose object
                // WAS dropped as stdlib-provided, fails the link. Nominate
                // it here; the fixed-point loop below protects it (keeps it)
                // whenever a kept sibling needs a symbol only it defines and
                // the stdlib doesn't provide — i.e. removal happens exactly
                // when the stdlib's own panic runtime covers the link.
                || m.contains("panic_unwind")
        })
        .cloned()
        .collect();
    if candidates.is_empty() {
        return Ok(lib_path.clone());
    }

    let defined_by_member = collect_archive_symbols_by_member(&nm, &abs_lib)
        .ok_or_else(|| anyhow::anyhow!("failed to inspect defined symbols of {lib_name}"))?;
    let undefined_by_member = collect_archive_undefined_by_member(&nm, &abs_lib)
        .ok_or_else(|| anyhow::anyhow!("failed to inspect undefined symbols of {lib_name}"))?;
    let stdlib_defined_by_member = collect_archive_provided_symbols_by_member(&nm, &abs_stdlib)
        .ok_or_else(|| anyhow::anyhow!("failed to inspect stdlib archive index"))?;
    if stdlib_defined_by_member.is_empty() {
        return Err(anyhow::anyhow!(
            "failed to inspect stdlib symbols (empty set)"
        ));
    }
    // A matching member NAME is only a coarse codegen-unit identity. The
    // staticlib wrapper's feature-dependent LTO can retain a different export
    // surface in that unit. In #8930 the reported bundled-streams build left
    // libperry_ext_http needing SenderTask::notify without a usable definition
    // in the matched stdlib unit. Record what that matching member can actually
    // provide so the fixed-point check never substitutes an unrelated
    // archive-wide export.
    let replacement_defined_by_candidate: std::collections::HashMap<
        String,
        std::collections::HashSet<String>,
    > = candidates
        .iter()
        .map(|candidate| {
            let defined = stdlib_members
                .iter()
                .filter(|member| member.contains(candidate.as_str()))
                .filter_map(|member| stdlib_defined_by_member.get(member))
                .flatten()
                .cloned()
                .collect();
            (candidate.clone(), defined)
        })
        .collect();
    // Fixed-point loop: start by assuming every candidate is removable, then
    // repeatedly protect (un-mark) any candidate whose symbols are still
    // needed by the current kept-set (members - to_remove), until a round
    // protects nothing new.
    let to_remove = shared_dep_members_to_remove(
        &candidates,
        &defined_by_member,
        &undefined_by_member,
        &replacement_defined_by_candidate,
        replacement_is_link_reachable,
    );
    if to_remove.is_empty() {
        return Ok(lib_path.clone());
    }
    for c in &candidates {
        if !to_remove.contains(c) {
            eprintln!(
                "[strip-dedup] {lib_name}: keeping bundled {c} — needed by a kept \
                 sibling and not safely replaceable by stdlib"
            );
        }
    }

    let tmp_base = strip_tmp_base();
    let extract_dir = tmp_base.join(format!("_{lib_name}_nosharedeps_extract"));
    let _ = std::fs::remove_dir_all(&extract_dir);
    std::fs::create_dir_all(&extract_dir)?;
    let trimmed_lib = tmp_base.join(format!("_{lib_name}_nosharedeps.lib"));
    let _ = std::fs::remove_file(&trimmed_lib);

    let extract_out = Command::new(&llvm_ar)
        .arg("x")
        .arg(&abs_lib)
        .current_dir(&extract_dir)
        .output()?;
    if !extract_out.status.success() {
        let stderr = String::from_utf8_lossy(&extract_out.stderr);
        return Err(anyhow::anyhow!("failed to extract {lib_name}: {stderr}"));
    }

    let localized_exports = localize_kept_shared_exports(
        &nm,
        &abs_lib,
        &extract_dir,
        candidates.iter().filter(|c| !to_remove.contains(*c)),
        &replacement_defined_by_candidate,
    )?;
    let mut ar_cmd = Command::new(&llvm_ar);
    ar_cmd.arg("crs").arg(&trimmed_lib);
    for member in &members {
        if to_remove.contains(member) {
            continue;
        }
        ar_cmd.arg(extract_dir.join(member));
    }
    let ar_out = ar_cmd.output()?;
    if !ar_out.status.success() {
        let stderr = String::from_utf8_lossy(&ar_out.stderr);
        return Err(anyhow::anyhow!(
            "failed to create shared-deps-stripped archive for {lib_name}: {stderr}"
        ));
    }

    eprintln!(
        "[strip-dedup] {lib_name}: dropped {} bundled member(s) also provided by stdlib \
         (shared transitive deps, fixed-point safe); localized {localized_exports} kept export(s)",
        to_remove.len()
    );
    let _ = std::fs::remove_dir_all(&extract_dir);
    Ok(trimmed_lib)
}

fn shared_dep_members_to_remove(
    candidates: &std::collections::BTreeSet<String>,
    defined_by_member: &std::collections::HashMap<String, std::collections::HashSet<String>>,
    undefined_by_member: &std::collections::HashMap<String, std::collections::HashSet<String>>,
    replacement_defined_by_candidate: &std::collections::HashMap<
        String,
        std::collections::HashSet<String>,
    >,
    replacement_is_link_reachable: bool,
) -> std::collections::BTreeSet<String> {
    // If the final link cannot reach the replacement archive after a retained
    // wrapper opens a reference, its armap proves nothing about substituting
    // any candidate. Keep the wrapper intact; external user-object references
    // are not part of `undefined_by_member`, so per-symbol pruning would not be
    // conservative in this link shape (#9276).
    if !replacement_is_link_reachable {
        return std::collections::BTreeSet::new();
    }
    let empty = std::collections::HashSet::new();
    let mut to_remove = candidates.clone();
    loop {
        let kept_undefined: std::collections::HashSet<&String> = undefined_by_member
            .iter()
            .filter(|(m, _)| !to_remove.contains(m.as_str()))
            .flat_map(|(_, syms)| syms.iter())
            .collect();
        let mut protected_this_round = false;
        for c in to_remove.clone().iter() {
            let defined = defined_by_member.get(c).unwrap_or(&empty);
            let replacement_defined = replacement_defined_by_candidate.get(c).unwrap_or(&empty);
            let still_needed = kept_undefined.iter().any(|s| {
                defined.contains(*s)
                    && (!replacement_defined.contains(*s) || requires_bundled_native_companion(s))
            });
            if still_needed {
                to_remove.remove(c);
                protected_this_round = true;
            }
        }
        if !protected_this_round {
            break;
        }
    }
    to_remove
}

/// Native objects emitted by Ring's build script are one half of the Ring
/// crate artifact. They are not interchangeable with a same-named object from
/// another staticlib merely because both archives advertise the same stable
/// `ring_core_<version>__*` C ABI in their symbol indexes. If fixed-point
/// pruning has to keep a wrapper's Ring Rust CGU (for a wrapper-specific
/// monomorphization), keep the C/assembly members that satisfy its Ring ABI as
/// well. Otherwise the reduced wrapper contains the Rust half alone and ELF
/// links fail with hundreds of undefined `ring_core_*` references.
fn requires_bundled_native_companion(symbol: &str) -> bool {
    symbol.trim_start_matches('_').starts_with("ring_core_")
}

mod rewrite_symbols;
use rewrite_symbols::{is_panic_unwind_symbol, rewrite_member_symbols};

mod object_format;
use object_format::object_is_coff;

mod kept_overlap;
use kept_overlap::localize_kept_shared_exports;
mod android_jni;
mod nm_command;
mod stub_symbols;
pub(super) use android_jni::localize_bundled_jni_in_stdlib;
use nm_command::nm_command;
pub(super) use stub_symbols::localize_stdlib_stub_symbols;
use stub_symbols::strip_members_present_in_reference;

/// Tier-3 (tvOS/watchOS, no prebuilt std): perry-stdlib is built with
/// `-Zbuild-std` and bundles its own copy of std's allocator/panic runtime
/// shims, which duplicate the ones in runtime_lib (the canonical provider) →
/// `ld64.lld: duplicate symbol`. Localize those shims in the stdlib copy.
/// No-op (clone) on every other target; a strip failure is non-fatal and
/// falls back to the original archive.
pub(super) fn dedup_stdlib_for_tier3(_target: Option<&str>, stdlib: &PathBuf) -> PathBuf {
    // perry-stdlib is kept WHOLE on tier-3 and is the authoritative provider of
    // std/core/alloc + the allocator/panic shims. It is earliest on the link
    // line, so its std symbols win first-definition and stop ld64 from pulling
    // the duplicate std objects out of perry-runtime and the native binding lib
    // (which would then collide on e.g. `__rdl_alloc`). The de-duplication for
    // tier-3 happens on the *other* archives instead: [`dedup_runtime_for_tier3`]
    // strips perry-runtime's copies of stdlib's objects, and
    // [`dedup_native_lib_for_tier3`] localizes the native lib's allocator shims.
    // (Localizing the allocator *here* would leave no global allocator once the
    // runtime copy is stripped, producing undefined-symbol errors.)
    stdlib.clone()
}

/// Tier-3 (tvOS/watchOS) dedup for perry-runtime against perry-stdlib.
///
/// The auto-optimizer rebuilds perry-stdlib and perry-runtime from the same
/// `-Zbuild-std` crate graph, so perry-stdlib bundles byte-identical copies of
/// perry-runtime's std/core/alloc/perry_runtime objects. perry-stdlib is linked
/// whole and first (see [`dedup_stdlib_for_tier3`]), so strip every member from
/// perry-runtime that perry-stdlib already provides — leaving only the
/// runtime-unique members (e.g. the ios-game-loop variant object) and exactly
/// one copy of each symbol for ld64. No-op (clone) off tier-3.
pub(super) fn dedup_runtime_for_tier3(
    target: Option<&str>,
    runtime: &Path,
    stdlib: &Path,
) -> PathBuf {
    if matches!(target, Some("tvos") | Some("watchos")) {
        match strip_members_present_in_reference(runtime, stdlib, "") {
            Ok(t) => t,
            Err(e) => {
                eprintln!("[strip-dedup] runtime-vs-stdlib dedup skipped (non-fatal): {e}");
                runtime.to_path_buf()
            }
        }
    } else {
        runtime.to_path_buf()
    }
}

/// Tier-3 Apple (tvOS/watchOS) dedup for a per-crate native binding staticlib.
/// The crate is built by plain `cargo` with the user's own `+nightly` and
/// `-Zbuild-std` (Perry's workspace `[unstable]` table does not apply to it),
/// so it carries its own std, with the user's toolchain's features. Like
/// [`dedup_stdlib_for_tier3`] this removes the duplicated std objects (alloc/
/// panic/eh runtime: `__rust_drop_panic`, `__rdl_alloc`, ...) that would
/// collide with perry-runtime's source-built std at the final link. Skips
/// shared libs (`.so`, Android) and every non-tier-3 target (ios/macos use
/// prebuilt std and don't hit this). The user's std keeps its symbolizer;
/// the symbolizer gate does not cover user Rust libraries.
/// A strip failure is non-fatal and falls back to the original lib.
pub(super) fn dedup_native_lib_for_tier3(
    target: Option<&str>,
    lib_name: &str,
    lib: PathBuf,
) -> PathBuf {
    if matches!(target, Some("tvos") | Some("watchos")) && !lib_name.ends_with(".so") {
        let trimmed = match strip_duplicate_objects_from_lib(&lib) {
            Ok(trimmed) => trimmed,
            Err(e) => {
                eprintln!("[strip-dedup] skipped for native lib {lib_name} (non-fatal): {e}");
                lib
            }
        };
        // The member-subset trim removes the native crate's std objects that are
        // a clean subset of perry-stdlib, but its allocator/panic/EH shim cgu
        // (`alloc-*.rcgu.o`) carries extra monomorphizations so it survives — and
        // its `__rdl_alloc` / `rust_eh_personality` / … globals then collide with
        // perry-stdlib's. Localize those shim symbols here so perry-stdlib stays
        // the single global allocator.
        match strip_duplicate_objects_from_well_known_lib(&trimmed) {
            Ok(localized) => localized,
            Err(e) => {
                eprintln!(
                    "[strip-dedup] allocator localize skipped for native lib {lib_name} (non-fatal): {e}"
                );
                trimmed
            }
        }
    } else {
        lib
    }
}

#[cfg(test)]
mod strip_dedup_tests;

#[cfg(test)]
mod strip_tmp_base_tests;
