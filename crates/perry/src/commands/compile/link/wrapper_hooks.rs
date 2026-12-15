//! Wrapper install hooks the runtime calls lazily.
//!
//! A program links a wrapper archive whose install hook its entry prologue
//! need not call: a `child_process` program links perry-ext-net because a
//! child's stdio pipes are `net.Socket`s, and perry-runtime runs
//! `js_ext_net_nm_install` (`node:net` alone) at the first pipe socket,
//! through a weak reference. A weak reference pulls no archive member, so that
//! hook is named as an undefined symbol on the link line. It is the only one:
//! an undefined symbol is also a `--gc-sections` root, and every other
//! wrapper hook is the entry prologue's to name, for the modules the program
//! imports. ELF and COFF resolve the runtime's undefined weak reference to
//! null by themselves when no perry-ext-net is linked. Mach-O has no such
//! reference: left undefined, it became a weak import that dyld looked up by
//! name in the flat namespace, where another image of the process could bind
//! it. So a Darwin link without perry-ext-net carries an object that defines
//! the hook as a private null ([`absent_hook_object`]).

use std::path::{Path, PathBuf};
use std::process::Command;

/// The install hook perry-runtime calls lazily (child_process pipe sockets),
/// and the wrapper archive that defines it.
const LAZY_RUNTIME_HOOK: &str = "js_ext_net_nm_install";
const LAZY_RUNTIME_HOOK_LIB: &str = "perry_ext_net";

pub(super) fn add_link_args(
    cmd: &mut Command,
    darwin: bool,
    direct_apple: bool,
    xlinker_apple: bool,
    well_known_libs: &[PathBuf],
) {
    let prefix = if darwin { "_" } else { "" };
    let mut arg = |flag: &str, symbol: &str| {
        let symbol = format!("{prefix}{symbol}");
        if direct_apple {
            cmd.arg(flag).arg(symbol);
        } else if xlinker_apple {
            cmd.arg("-Xlinker").arg(flag).arg("-Xlinker").arg(symbol);
        } else {
            cmd.arg(format!("-Wl,{flag},{symbol}"));
        }
    };
    if links_lazy_hook(well_known_libs) {
        arg("-u", LAZY_RUNTIME_HOOK);
    }
}

fn links_lazy_hook(well_known_libs: &[PathBuf]) -> bool {
    well_known_libs.iter().any(|lib| {
        lib.file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem.trim_start_matches("lib") == LAZY_RUNTIME_HOOK_LIB)
    })
}

/// The module text of the Darwin object that defines the lazy hook as a
/// private absolute null.
fn absent_hook_ir(triple: Option<&str>) -> String {
    let mut ir = String::new();
    if let Some(triple) = triple {
        ir.push_str(&format!("target triple = \"{triple}\"\n"));
    }
    ir.push_str(&format!(
        "module asm \".private_extern _{LAZY_RUNTIME_HOOK}\"\nmodule asm \"_{LAZY_RUNTIME_HOOK} = 0\"\n"
    ));
    ir
}

/// A Darwin link that links no perry-ext-net: the object (written under
/// `dir`) that resolves the runtime's weak reference to the lazy hook to null
/// when the image is linked. `None` elsewhere, and when perry-ext-net defines
/// the hook.
pub(in crate::commands::compile) fn absent_hook_object(
    darwin: bool,
    target: Option<&str>,
    well_known_libs: &[PathBuf],
    dir: &Path,
) -> anyhow::Result<Option<PathBuf>> {
    if !darwin || links_lazy_hook(well_known_libs) {
        return Ok(None);
    }
    let triple = target.and_then(perry_codegen::resolve_target_triple);
    let object = perry_codegen::linker::compile_ll_to_object(
        &absent_hook_ir(triple.as_deref()),
        triple.as_deref(),
    )?;
    std::fs::create_dir_all(dir)?;
    let path = dir.join("perry_absent_lazy_hook.o");
    super::function_layout::write_atomically(&path, object)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(darwin: bool, direct: bool, libs: &[&str]) -> Vec<String> {
        let mut cmd = Command::new("linker");
        let libs: Vec<PathBuf> = libs.iter().map(PathBuf::from).collect();
        add_link_args(&mut cmd, darwin, direct, false, &libs);
        cmd.get_args()
            .map(|arg| arg.to_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn a_linked_wrapper_hook_is_forced_into_the_link() {
        assert_eq!(
            arguments(false, false, &["/x/libperry_ext_net.a"]),
            vec!["-Wl,-u,js_ext_net_nm_install"]
        );
        assert_eq!(
            arguments(true, true, &["/x/libperry_ext_net.a"]),
            vec!["-u", "_js_ext_net_nm_install"]
        );
        // Another wrapper's module hook is the entry prologue's to name.
        assert!(arguments(false, false, &["/x/libperry_ext_ws.a"]).is_empty());
    }

    /// No link admits the hook by name: a Darwin link without perry-ext-net
    /// defines it as a private null instead, and every other link needs none.
    #[test]
    fn only_a_darwin_link_without_the_wrapper_defines_the_hook_as_null() {
        assert!(arguments(true, false, &[]).is_empty());
        assert!(arguments(false, false, &[]).is_empty());
        let ir = absent_hook_ir(Some("arm64-apple-macosx15.0.0"));
        assert!(
            ir.contains("module asm \".private_extern _js_ext_net_nm_install\""),
            "{ir}"
        );
        assert!(
            ir.contains("module asm \"_js_ext_net_nm_install = 0\""),
            "{ir}"
        );
        let dir = tempfile::tempdir().unwrap();
        let net = [PathBuf::from("/x/libperry_ext_net.a")];
        for (darwin, libs) in [(false, &[][..]), (true, &net[..]), (false, &net[..])] {
            assert!(absent_hook_object(darwin, None, libs, dir.path())
                .unwrap()
                .is_none());
        }
    }

    /// Concurrent compiles of one project share the cache directory: a link
    /// never reads the object while another compile, or thread, rewrites it.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_rewrite_never_exposes_a_partial_object() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Relaxed);
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = absent_hook_object(true, None, &[], dir.path())
            .unwrap()
            .unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| {
                let mut short = 0;
                while !done.load(Ordering::Relaxed) {
                    if std::fs::read(&path).map_or(0, |b| b.len() as u64) != size {
                        short += 1;
                    }
                }
                short
            });
            let writers: Vec<_> = (0..2)
                .map(|_| {
                    scope.spawn(|| {
                        (0..100)
                            .map(|_| absent_hook_object(true, None, &[], dir.path()).map(|_| ()))
                            .collect::<anyhow::Result<Vec<_>>>()
                    })
                })
                .collect();
            let stop = Stop(&done);
            let written: Vec<_> = writers.into_iter().map(|w| w.join().unwrap()).collect();
            drop(stop);
            assert_eq!(reader.join().unwrap(), 0);
            for result in written {
                result.unwrap();
            }
        });
        let stray: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(stray.len(), 1, "{stray:?}");
    }

    /// The Mach-O proof: a weak reference to the hook links without `-U` and
    /// reads null, and the image imports nothing for it.
    #[cfg(target_os = "macos")]
    #[test]
    fn darwin_image_without_the_wrapper_imports_no_hook() {
        let dir = tempfile::tempdir().unwrap();
        let object = absent_hook_object(true, None, &[], dir.path())
            .unwrap()
            .unwrap();
        let main = dir.path().join("main.c");
        std::fs::write(
            &main,
            r#"
            extern void js_ext_net_nm_install(void) __attribute__((weak_import, visibility("hidden")));
            int main(void) { return &js_ext_net_nm_install != 0; }
            "#,
        )
        .unwrap();
        let image = dir.path().join("image");
        let linked = Command::new("cc")
            .arg(&main)
            .arg(&object)
            .arg("-o")
            .arg(&image)
            .output()
            .unwrap();
        assert!(
            linked.status.success(),
            "{}",
            String::from_utf8_lossy(&linked.stderr)
        );
        assert!(Command::new(&image).status().unwrap().success());
        let symbols = Command::new("nm").arg("-m").arg(&image).output().unwrap();
        let symbols = String::from_utf8_lossy(&symbols.stdout);
        let hook: Vec<_> = symbols
            .lines()
            .filter(|l| l.contains("_js_ext_net_nm_install"))
            .collect();
        assert!(
            !hook.is_empty() && hook.iter().all(|l| l.contains("(absolute) non-external")),
            "{hook:?}"
        );
    }
}
