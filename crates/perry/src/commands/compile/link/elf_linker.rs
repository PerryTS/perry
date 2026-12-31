//! lld as the linker of a native glibc Linux executable: the default of a
//! debug build (`--debug`), opt-in otherwise (`PERRY_LINK_LLD=1`); GNU ld (the
//! `cc` default) stays the default of a normal build.
//!
//! A debug build wants the short link: lld without the default hot-text and
//! hot-data orders (layout only, `hot_text_order`) takes 55 to 70% less CPU
//! time than GNU ld with them. The user's own choice wins: any `PERRY_LINK_LLD` value,
//! or a linker named in `PERRY_EXTRA_LINK_ARGS`.
//!
//! lld lays the same inputs out smaller (chess -94 744 B, -1.0%: `.rodata`
//! string merging, section padding) with the same code: no input section is
//! changed, dropped or folded, and start-up runs fewer ld.so instructions
//! (hello2 -2.4%). A normal build does not use it because it costs instructions:
//! the gcc-built C parts (mimalloc) call libc functions (mmap, memcpy,
//! clock_gettime, ...) through the PLT, and Rust code takes the same
//! functions' addresses through the GOT. GNU ld routes those PLT calls
//! through `.plt.got` (the GOT entry bound at start); lld gives each its own
//! lazily bound PLT slot, about 400 ld.so instructions on its first call
//! (chess +6K per run). `-z now` is worse; `-fno-plt` for the C parts removes
//! the cost but moves enough text to raise peak RSS by 256 KiB.
//!
//! Identical code folding (`--icf`) is never used by default:
//! * `--icf=all` folds generated JS bodies with equal code, and lld drops the
//!   folded body's `perry_fnrec` record, so a stack frame of one names the
//!   other (`error.stack`). Runtime code compares function addresses as
//!   identity (`info.code == <thunk>`), and value-stored thunks fold too.
//! * `--icf=safe` folds nothing: neither rustc nor perry's codegen emits the
//!   address-significance table it needs.
//! * `--keep-unique` resolves global symbols only; most runtime functions
//!   are local after LTO.
//!
//! Kept as GNU ld has it: the fixed base 0x400000 (lld's own default is
//! 0x200000; the base must stay above the NaN-box handle band) and the
//! separate code segment. The default hot-text order works under lld with
//! its run in its own output section (`hot_text_order`).
//!
//! `PERRY_LINK_LLD=1` (or `on`, `lld`) links with lld when `ld.lld` 13 or
//! newer is on PATH, GNU ld otherwise. `PERRY_LINK_LLD=icf-all` adds
//! `--icf=all` for measurement only (unsound, see above).
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// What the switch asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Gnu,
    Lld,
    LldIcfAll,
}

pub(super) fn mode_from(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("1" | "on" | "true" | "yes" | "lld") => Mode::Lld,
        Some("icf-all") => Mode::LldIcfAll,
        _ => Mode::Gnu,
    }
}

/// The linker this build asks for: the switch when it is set, else lld for a
/// debug build whose extra link arguments name no linker of their own.
fn requested(switch: Option<&str>, debug_build: bool, extra_args: &[String]) -> Mode {
    match switch.filter(|value| !value.trim().is_empty()) {
        None if debug_build && !names_a_linker(extra_args) => Mode::Lld,
        switch => mode_from(switch),
    }
}

/// `-fuse-ld=<linker>`, or clang's `--ld-path=<file>`.
fn names_a_linker(args: &[String]) -> bool {
    args.iter()
        .any(|arg| arg.starts_with("-fuse-ld=") || arg.starts_with("--ld-path="))
}

fn mode() -> Mode {
    requested(
        std::env::var("PERRY_LINK_LLD").ok().as_deref(),
        super::super::bootstrap::is_debug_build(),
        &super::extra_link_args(),
    )
}

/// What a debug build's choice of linker reads besides the environment, for
/// the whole-build cache: the `ld.lld` it would run. `None` in a normal build.
/// (The link cache needs no field for it: `-fuse-ld=lld` is on the line it
/// hashes.)
pub(in crate::commands::compile) fn debug_build_linker() -> Option<String> {
    super::super::bootstrap::is_debug_build().then(|| {
        find_on_path(std::env::var_os("PATH").as_deref())
            .map_or_else(String::new, |path| path.display().to_string())
    })
}

/// Oldest lld that accepts every flag of this link (`-z start-stop-gc`).
const MIN_LLD_MAJOR: u32 = 13;

/// The major version out of `ld.lld --version` ("Ubuntu LLD 22.1.8 (...)",
/// "LLD 18.1.3 (compatible with GNU linkers)").
pub(super) fn lld_major(version: &str) -> Option<u32> {
    let rest = &version[version.find("LLD ")? + 4..];
    rest.split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// `ld.lld` as `cc -fuse-ld=lld` finds it: the first one on PATH.
fn find_on_path(path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .map(|dir| dir.join("ld.lld"))
        .find(|candidate| candidate.is_file())
}

fn usable(ld_lld: &Path) -> bool {
    Command::new(ld_lld)
        .arg("--version")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| lld_major(&String::from_utf8_lossy(&out.stdout)))
        .is_some_and(|major| major >= MIN_LLD_MAJOR)
}

/// lld is on PATH and new enough (probed once per process).
fn lld_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        find_on_path(std::env::var_os("PATH").as_deref()).is_some_and(|p| usable(&p))
    })
}

/// Whether this link uses lld. `eligible`: a native glibc Linux executable
/// built on Linux with the default function layout (a recorded
/// `--function-order` keeps its GNU ld script).
pub(super) fn use_lld(eligible: bool) -> Option<Mode> {
    if !eligible {
        return None;
    }
    match mode() {
        Mode::Gnu => None,
        mode => lld_available().then_some(mode),
    }
}

/// Whether the link line `args` makes the `cc` driver run lld: its last
/// `-fuse-ld=` names lld. Besides [`add_link_args`], the cross links to
/// Linux pass `-fuse-ld=lld` themselves (`platform_cmd`: x86_64 from macOS,
/// the clang fallbacks of aarch64 and musl), and `PERRY_EXTRA_LINK_ARGS` can.
/// Those links need the lld flavor of the hot-text script too: lld rejects
/// the GNU one ("unable to insert .text before .text").
pub(super) fn driver_runs_lld<'a>(args: impl IntoIterator<Item = &'a std::ffi::OsStr>) -> bool {
    args.into_iter()
        .filter_map(|arg| arg.to_str()?.strip_prefix("-fuse-ld="))
        .last()
        .is_some_and(|linker| matches!(linker, "lld" | "ld.lld") || linker.ends_with("/ld.lld"))
}

pub(super) fn add_link_args(cmd: &mut Command, mode: Mode) {
    cmd.arg("-fuse-ld=lld");
    cmd.arg("-Wl,--image-base=0x400000");
    cmd.arg("-Wl,-z,separate-code");
    if mode == Mode::LldIcfAll {
        cmd.arg("-Wl,--icf=all");
    }
}

/// A debug build is linked again after every edit: lld merges no equal strings
/// and constants (`-O0`; the executable grows by the copies), computes no
/// build ID (nothing here or in the runtime reads the note) and writes no
/// symbol table that `strip` would only take out again.
pub(super) fn add_debug_link_args(cmd: &mut Command, without_symbols: bool) {
    cmd.args(["-Wl,-O0", "-Wl,--build-id=none"]);
    if without_symbols {
        cmd.arg("-Wl,--strip-all");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_opt_in() {
        assert_eq!(mode_from(None), Mode::Gnu);
        for on in ["1", "on", "true", "yes", "lld", " 1 "] {
            assert_eq!(mode_from(Some(on)), Mode::Lld, "{on}");
        }
        for off in ["off", "0", "false", "no", "gnu", ""] {
            assert_eq!(mode_from(Some(off)), Mode::Gnu, "{off}");
        }
        assert_eq!(mode_from(Some("icf-all")), Mode::LldIcfAll);
    }

    #[test]
    fn a_debug_build_takes_lld_unless_the_user_names_a_linker() {
        let args = |list: &[&str]| -> Vec<String> { list.iter().map(|a| a.to_string()).collect() };
        assert_eq!(requested(None, true, &[]), Mode::Lld);
        assert_eq!(requested(Some(""), true, &[]), Mode::Lld);
        assert_eq!(requested(None, true, &args(&["-Wl,-v"])), Mode::Lld);
        assert_eq!(requested(Some("off"), true, &[]), Mode::Gnu);
        assert_eq!(requested(Some("icf-all"), true, &[]), Mode::LldIcfAll);
        assert_eq!(requested(None, true, &args(&["-fuse-ld=bfd"])), Mode::Gnu);
        assert_eq!(requested(None, true, &args(&["--ld-path=/x"])), Mode::Gnu);
        // A normal build: the switch alone decides, as before.
        assert_eq!(requested(None, false, &[]), Mode::Gnu);
        assert_eq!(requested(Some("1"), false, &[]), Mode::Lld);
    }

    #[test]
    fn a_debug_link_leaves_the_symbols_out_when_nothing_reads_them() {
        let args = |without_symbols| {
            let mut cmd = Command::new("cc");
            add_debug_link_args(&mut cmd, without_symbols);
            cmd.get_args().map(|a| a.to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(args(false), ["-Wl,-O0", "-Wl,--build-id=none"]);
        assert_eq!(args(true).last().unwrap(), "-Wl,--strip-all");
    }

    #[test]
    fn the_version_line_gives_the_major() {
        assert_eq!(
            lld_major("Ubuntu LLD 22.1.8 (compatible with GNU linkers)"),
            Some(22)
        );
        assert_eq!(
            lld_major("LLD 12.0.1 (compatible with GNU linkers)"),
            Some(12)
        );
        assert_eq!(lld_major("GNU ld (GNU Binutils) 2.42"), None);
    }

    #[test]
    fn a_link_line_runs_lld_when_its_last_fuse_ld_names_lld() {
        let runs = |args: &[&str]| driver_runs_lld(args.iter().map(std::ffi::OsStr::new));
        // The native lld link (`add_link_args`).
        let mut native = Command::new("cc");
        add_link_args(&mut native, Mode::Lld);
        assert!(driver_runs_lld(native.get_args()));
        // The cross links' own lines (`platform_cmd`).
        assert!(runs(&[
            "-target",
            "x86_64-unknown-linux-gnu",
            "-fuse-ld=lld"
        ]));
        assert!(runs(&[
            "-target",
            "aarch64-unknown-linux-gnu",
            "-fuse-ld=lld"
        ]));
        assert!(runs(&[
            "-target",
            "x86_64-unknown-linux-musl",
            "-fuse-ld=lld",
            "-static"
        ]));
        assert!(runs(&["-fuse-ld=/usr/lib/llvm-22/bin/ld.lld"]));
        // GNU ld: no switch, or a later one that names another linker.
        assert!(!runs(&[]));
        assert!(!runs(&["-Wl,--gc-sections", "-no-pie"]));
        assert!(!runs(&["-fuse-ld=lld", "-fuse-ld=bfd"]));
        assert!(!runs(&["-fuse-ld=gold"]));
        assert!(runs(&["-fuse-ld=bfd", "-fuse-ld=lld"]));
    }

    #[test]
    fn lld_is_found_on_path_only() {
        let dir = std::env::temp_dir().join(format!("perry-lld-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(find_on_path(Some(dir.as_os_str())), None);
        std::fs::write(dir.join("ld.lld"), b"").unwrap();
        let path = std::env::join_paths([Path::new("/nonexistent-perry"), &dir]).unwrap();
        assert_eq!(find_on_path(Some(&path)), Some(dir.join("ld.lld")));
        // Not executable as a linker: not usable.
        assert!(!usable(&dir.join("ld.lld")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
